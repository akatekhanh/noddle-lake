//! The data plane's statement log (M2): every finished statement, text and
//! profile included, appended as one JSON line to a file per UTC day under
//! the gateway's history directory. Rows are never written. It stays in the
//! data plane; only the M1 part goes to the control plane.

use crate::domain::statements::StatementRecord;
use crate::ports::warehouse::StatementLog;
use std::path::PathBuf;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct HistoryFile {
    dir: PathBuf,
    /// One writer at a time, so lines never interleave.
    lock: Mutex<()>,
}

fn day_file(ms: i64) -> String {
    let day = chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(|| "unknown".into(), |t| t.format("%Y-%m-%d").to_string());
    format!("statements-{day}.jsonl")
}

fn io(e: std::io::Error) -> String {
    format!("statement log: {}", e.kind())
}

impl HistoryFile {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lock: Mutex::new(()),
        }
    }

    /// The log's files, newest day first.
    async fn files(&self) -> Result<Vec<PathBuf>, String> {
        let mut dir = match tokio::fs::read_dir(&self.dir).await {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(io(e)),
        };
        let mut files = vec![];
        while let Some(entry) = dir.next_entry().await.map_err(io)? {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("statements-") && name.ends_with(".jsonl") {
                files.push(entry.path());
            }
        }
        files.sort();
        files.reverse();
        Ok(files)
    }
}

#[async_trait::async_trait]
impl StatementLog for HistoryFile {
    async fn append(&self, record: &StatementRecord) -> Result<(), String> {
        let mut line = serde_json::to_string(record).map_err(|e| e.to_string())?;
        line.push('\n');
        let _guard = self.lock.lock().await;
        tokio::fs::create_dir_all(&self.dir).await.map_err(io)?;
        let when = record.finished_at.unwrap_or(record.started_at);
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(day_file(when)))
            .await
            .map_err(io)?;
        file.write_all(line.as_bytes()).await.map_err(io)?;
        file.flush().await.map_err(io)
    }

    async fn find(&self, id: Uuid) -> Result<Option<StatementRecord>, String> {
        let needle = id.to_string();
        for path in self.files().await? {
            let text = tokio::fs::read_to_string(&path).await.map_err(io)?;
            let found = text
                .lines()
                .rev()
                .filter(|l| l.contains(&needle))
                .filter_map(|l| serde_json::from_str::<StatementRecord>(l).ok())
                .find(|r| r.id == id);
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }
}
