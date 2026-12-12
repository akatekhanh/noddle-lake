//! PayloadSpool over the AI gateway's payload log directory
//! (LAKE_AI_GATEWAY_PAYLOAD_DIR): `<dir>/<workspace>/<yyyy-mm-dd>.jsonl`,
//! each with a `<file>.exported` sidecar holding the byte offset already in
//! ai.gateway_requests. A crash between the MERGE and the sidecar write
//! exports the same lines again, which the MERGE on request_id absorbs.

use std::path::{Path, PathBuf};

use tokio::io::{AsyncReadExt, AsyncSeekExt};
use uuid::Uuid;

use crate::ports::{PayloadSpool, SpoolBatch, SpoolMark};

/// Most bytes read from one file per batch.
const MAX_READ: u64 = 8 * 1024 * 1024;

pub struct PayloadDir {
    dir: PathBuf,
}

impl PayloadDir {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".exported");
    PathBuf::from(name)
}

async fn exported(path: &Path) -> u64 {
    tokio::fs::read_to_string(sidecar(path))
        .await
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// The log files of a workspace, oldest first.
async fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.to_string()),
    };
    while let Some(e) = entries.next_entry().await.map_err(|e| e.to_string())? {
        let path = e.path();
        if path.extension().is_some_and(|x| x == "jsonl") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Complete lines of `bytes` (up to `max`), and the bytes they span.
fn complete_lines(bytes: &[u8], max: usize) -> (Vec<String>, u64) {
    let (mut lines, mut used) = (Vec::new(), 0usize);
    while lines.len() < max {
        let Some(end) = bytes[used..].iter().position(|b| *b == b'\n') else {
            break;
        };
        let line = String::from_utf8_lossy(&bytes[used..used + end]).into_owned();
        used += end + 1;
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    (lines, u64::try_from(used).unwrap_or(0))
}

async fn read_from(path: &Path, offset: u64) -> Result<Vec<u8>, String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| e.to_string())?;
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    file.take(MAX_READ)
        .read_to_end(&mut buf)
        .await
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

#[async_trait::async_trait]
impl PayloadSpool for PayloadDir {
    async fn read(&self, workspace: Uuid, max_lines: usize) -> Result<SpoolBatch, String> {
        let mut batch = SpoolBatch {
            lines: Vec::new(),
            marks: Vec::new(),
        };
        for path in files(&self.dir.join(workspace.to_string())).await? {
            let left = max_lines.saturating_sub(batch.lines.len());
            if left == 0 {
                break;
            }
            let offset = exported(&path).await;
            let (lines, used) = complete_lines(&read_from(&path, offset).await?, left);
            if used == 0 {
                continue;
            }
            batch.lines.extend(lines);
            batch.marks.push(SpoolMark {
                workspace,
                file: path.to_string_lossy().into_owned(),
                offset: offset + used,
            });
        }
        Ok(batch)
    }

    async fn commit(&self, marks: &[SpoolMark]) -> Result<(), String> {
        for m in marks {
            let target = sidecar(Path::new(&m.file));
            let tmp = target.with_extension("exported.tmp");
            tokio::fs::write(&tmp, m.offset.to_string())
                .await
                .map_err(|e| e.to_string())?;
            tokio::fs::rename(&tmp, &target)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_complete_lines_past_the_exported_offset() {
        let root = std::env::temp_dir().join(format!("spool-{}", Uuid::new_v4()));
        let ws = Uuid::new_v4();
        let dir = root.join(ws.to_string());
        tokio::fs::create_dir_all(&dir).await.unwrap();
        tokio::fs::write(dir.join("2026-12-10.jsonl"), "a\nb\n")
            .await
            .unwrap();
        tokio::fs::write(dir.join("2026-12-11.jsonl"), "c\npartial")
            .await
            .unwrap();
        let spool = PayloadDir::new(root.clone());
        let b = spool.read(ws, 2).await.unwrap();
        assert_eq!(b.lines, ["a", "b"]);
        spool.commit(&b.marks).await.unwrap();
        let b = spool.read(ws, 10).await.unwrap();
        assert_eq!(b.lines, ["c"], "a partial line waits for its newline");
        spool.commit(&b.marks).await.unwrap();
        assert!(spool.read(ws, 10).await.unwrap().lines.is_empty());
        assert!(
            spool
                .read(Uuid::new_v4(), 10)
                .await
                .unwrap()
                .lines
                .is_empty()
        );
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
}
