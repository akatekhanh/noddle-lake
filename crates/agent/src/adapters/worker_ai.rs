//! A worker's AI side (phase 14, P14c): the three variables a sql job
//! calling AI functions gets, and its stderr read for `ai_progress` counts.

use crate::domain::ai::{AiUsage, PROGRESS_EVENT, egress};
use crate::ports::AiRun;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{ChildStderr, Command};
use tokio::sync::mpsc::UnboundedSender;

/// LAKE_AI_GATEWAY_URL (this plane's AI gateway: the one address the
/// worker's sandbox opens for it), LAKE_AI_TOKEN and LAKE_AI_DEFAULTS.
/// Without a gateway the worker's functions say none is configured.
pub(super) fn env(cmd: &mut Command, gateway_url: Option<&str>, ai: &AiRun) {
    if let Some(url) = gateway_url {
        tracing::debug!(
            egress = egress(url).unwrap_or_default(),
            "the job calls AI functions"
        );
        cmd.env("LAKE_AI_GATEWAY_URL", url);
    }
    cmd.env("LAKE_AI_TOKEN", ai.access.expose_token())
        .env("LAKE_AI_DEFAULTS", &ai.access.defaults_json);
}

/// Forwards the counts of the worker's `ai_progress` lines; every other
/// stderr line is dropped unread (it may quote values).
pub(super) async fn read_progress(stderr: ChildStderr, tx: UnboundedSender<AiUsage>) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value["event"] == PROGRESS_EVENT
            && let Some(usage) = AiUsage::from_line(&value)
        {
            let _ = tx.send(usage);
        }
    }
}
