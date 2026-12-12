//! StatementArchive over the query gateway's statement log directory
//! (LAKE_GATEWAY_HISTORY_DIR, shared with the gateway in the data plane):
//! `<dir>/statements-<yyyy-mm-dd>.jsonl`, one finished statement per line.
//! Only lines that mention a cued statement id are returned; the log is
//! never changed (the MERGE on statement_id makes a re-export harmless).
//!
//! The agent also writes to the log: the statements of its sql jobs
//! (StatementJournal), each agent process to its own file per day,
//! `statements-<yyyy-mm-dd>.agent-<instance>.jsonl`, so its lines never
//! interleave with the gateway's; every reader of the log matches both.

use std::collections::BTreeSet;
use std::path::PathBuf;

use uuid::Uuid;

use tokio::io::AsyncWriteExt;

use crate::domain::query_history::log_file_may_hold;
use crate::ports::{StatementArchive, StatementJournal};

pub struct StatementLogDir {
    dir: PathBuf,
    /// This process's file name part, so writers never share a file.
    instance: String,
    /// One append at a time, so this process's lines never interleave.
    lock: tokio::sync::Mutex<()>,
}

impl StatementLogDir {
    pub fn new(dir: PathBuf) -> Self {
        let instance = Uuid::new_v4().simple().to_string()[..8].to_string();
        Self {
            dir,
            instance,
            lock: tokio::sync::Mutex::new(()),
        }
    }

    /// This process's file for the UTC day of `ms`.
    fn day_file(&self, ms: i64) -> PathBuf {
        let day = chrono::DateTime::from_timestamp_millis(ms)
            .map_or_else(|| "unknown".into(), |t| t.format("%Y-%m-%d").to_string());
        self.dir
            .join(format!("statements-{day}.agent-{}.jsonl", self.instance))
    }
}

fn io(e: &std::io::Error) -> String {
    format!("statement log: {}", e.kind())
}

#[async_trait::async_trait]
impl StatementArchive for StatementLogDir {
    async fn lines_of(&self, ids: &BTreeSet<Uuid>, since_ms: i64) -> Result<Vec<String>, String> {
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(io(&e)),
        };
        let mut files = vec![];
        while let Some(entry) = entries.next_entry().await.map_err(|e| io(&e))? {
            let name = entry.file_name().to_string_lossy().to_string();
            if log_file_may_hold(&name, since_ms) {
                files.push(entry.path());
            }
        }
        files.sort();
        let needles: Vec<String> = ids.iter().map(Uuid::to_string).collect();
        let mut out = vec![];
        for path in files {
            let text = tokio::fs::read_to_string(&path).await.map_err(|e| io(&e))?;
            out.extend(
                text.lines()
                    .filter(|l| needles.iter().any(|n| l.contains(n.as_str())))
                    .map(str::to_string),
            );
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl StatementJournal for StatementLogDir {
    async fn append(&self, line: &str, finished_at_ms: i64) -> Result<(), String> {
        let mut text = line.replace('\n', " ");
        text.push('\n');
        let _guard = self.lock.lock().await;
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(|e| io(&e))?;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.day_file(finished_at_ms))
            .await
            .map_err(|e| io(&e))?;
        file.write_all(text.as_bytes()).await.map_err(|e| io(&e))?;
        file.flush().await.map_err(|e| io(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_lines_of_the_cued_ids_from_the_start_day_on() {
        let dir = std::env::temp_dir().join(format!("stmt-log-{}", Uuid::new_v4()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        tokio::fs::write(
            dir.join("statements-2025-12-05.jsonl"),
            format!("{{\"id\":\"{a}\"}}\n"),
        )
        .await
        .unwrap();
        tokio::fs::write(
            dir.join("statements-2025-12-06.jsonl"),
            format!("{{\"id\":\"{a}\",\"n\":2}}\n{{\"id\":\"{b}\"}}\n"),
        )
        .await
        .unwrap();
        let log = StatementLogDir::new(dir.clone());
        let ids = BTreeSet::from([a]);
        let lines = log.lines_of(&ids, 1_765_000_000_000).await.unwrap();
        assert_eq!(lines, vec![format!("{{\"id\":\"{a}\",\"n\":2}}")]);
        let none = StatementLogDir::new(dir.join("missing"));
        assert!(none.lines_of(&ids, 0).await.unwrap().is_empty());
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[tokio::test]
    async fn written_lines_go_to_this_agent_s_own_day_file_and_read_back() {
        let dir = std::env::temp_dir().join(format!("stmt-log-{}", Uuid::new_v4()));
        let log = StatementLogDir::new(dir.clone());
        let id = Uuid::new_v4();
        let day = 1_765_000_000_000; // 2025-12-06
        log.append(&format!("{{\"id\":\"{id}\"}}"), day)
            .await
            .unwrap();
        log.append(&format!("{{\"id\":\"{id}\",\"n\":2}}"), day)
            .await
            .unwrap();
        let file = log.day_file(day);
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("statements-2025-12-06.agent-"), "{name}");
        assert!(log_file_may_hold(&name, day));
        let lines = log.lines_of(&BTreeSet::from([id]), day).await.unwrap();
        assert_eq!(lines.len(), 2);
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }
}
