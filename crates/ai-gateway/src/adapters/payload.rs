//! The payload log of endpoints with payload logging: JSON lines in the
//! data plane, `<dir>/<workspace>/<yyyy-mm-dd>.jsonl` (UTC). Payloads never
//! leave the data plane and never go to the tracing log.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use crate::ports::{PayloadLog, PayloadRecord};

pub struct PayloadFiles {
    dir: PathBuf,
}

impl PayloadFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

#[async_trait::async_trait]
impl PayloadLog for PayloadFiles {
    async fn append(&self, r: &PayloadRecord) -> Result<(), String> {
        let day = DateTime::<Utc>::from_timestamp_millis(r.at)
            .unwrap_or_else(Utc::now)
            .format("%Y-%m-%d");
        let dir = self.dir.join(r.workspace_id.to_string());
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| e.to_string())?;
        let mut line = json!({
            "request_id": r.request_id,
            "account_id": r.account_id,
            "workspace_id": r.workspace_id,
            "endpoint": r.endpoint,
            "principal": r.principal,
            "served_entity": r.served_entity,
            "at": r.at,
            "status": r.status,
            "status_code": r.status_code,
            "input_tokens": r.input_tokens,
            "output_tokens": r.output_tokens,
            "latency_ms": r.latency_ms,
            "request": r.request,
            "response": r.response,
        })
        .to_string();
        line.push('\n');
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{day}.jsonl")))
            .await
            .map_err(|e| e.to_string())?;
        file.write_all(line.as_bytes())
            .await
            .map_err(|e| e.to_string())
    }
}
