//! One warehouse statement's life (openapi Statement): pending while its
//! warehouse starts, running, then succeeded, failed or cancelled - each
//! terminal state final. The record holds the text and the profile (M2), so
//! it lives only in the data plane; `history_entry` is the M1 part the
//! control plane may keep (business-spec insights.query_history).

use super::profile::Profile;
use super::refusal::RefusedSecurable;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Where warehouse statements come from (QueryHistoryEntry.source).
pub const SOURCE: &str = "sql_editor";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Running => "running",
            Status::Succeeded => "succeeded",
            Status::Failed => "failed",
            Status::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Status::Succeeded | Status::Failed | Status::Cancelled)
    }

    /// The history status: a statement waiting for its warehouse is running.
    pub fn history(self) -> &'static str {
        match self {
            Status::Pending => "running",
            other => other.as_str(),
        }
    }
}

/// Why a statement failed: a UC error code and a message for its author.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub error_code: String,
    pub message: String,
    /// The securables a refusal was about (G1), when known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<RefusedSecurable>,
}

impl Failure {
    pub fn new(error_code: &str, message: impl Into<String>) -> Self {
        Failure {
            error_code: error_code.to_string(),
            message: message.into(),
            details: vec![],
        }
    }

    /// The same failure naming the securables it was about.
    pub fn about(mut self, details: Vec<RefusedSecurable>) -> Self {
        self.details = details;
        self
    }
}

/// Rows of a succeeded statement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    /// (name, type) per column.
    pub columns: Vec<(String, String)>,
    pub rows: Vec<Vec<Value>>,
    /// More rows matched than row_limit.
    pub truncated: bool,
}

/// Who ran a statement, where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub account_id: Option<Uuid>,
    pub workspace_id: Uuid,
    /// The data token's subject.
    pub author: Uuid,
    /// The author's principal name (from the control plane).
    pub principal: String,
    pub warehouse_id: Uuid,
    pub warehouse_name: String,
}

/// What was submitted: the text (M2), its kind and the tables it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submitted {
    pub text: String,
    pub kind: String,
    pub tables: Vec<String>,
}

/// A statement as the data plane keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatementRecord {
    pub id: Uuid,
    pub origin: Origin,
    /// The statement as sent (M2).
    pub text: String,
    pub kind: String,
    pub tables: Vec<String>,
    pub status: Status,
    pub error: Option<Failure>,
    #[serde(skip)]
    pub result: Option<Rows>,
    pub row_count: Option<i64>,
    pub bytes_read: Option<i64>,
    pub profile: Option<Profile>,
    /// Epoch ms.
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

/// The M1 part of a statement (openapi QueryHistoryEntry): never the text,
/// the rows, the error message or the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub statement_id: Uuid,
    pub account_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub principal: String,
    pub compute_id: Uuid,
    pub compute_name: String,
    pub source: String,
    pub statement_kind: String,
    pub tables: Vec<String>,
    pub status: String,
    pub error_class: Option<String>,
    pub started_at: i64,
    pub duration_ms: Option<i64>,
    pub rows: Option<i64>,
    pub bytes_read: Option<i64>,
}

impl StatementRecord {
    /// A statement accepted at `now` (epoch ms), waiting for its warehouse.
    pub fn accepted(id: Uuid, origin: Origin, what: Submitted, now: i64) -> Self {
        StatementRecord {
            id,
            origin,
            text: what.text,
            kind: what.kind,
            tables: what.tables,
            status: Status::Pending,
            error: None,
            result: None,
            row_count: None,
            bytes_read: None,
            profile: None,
            started_at: now,
            finished_at: None,
        }
    }

    pub fn duration_ms(&self) -> Option<i64> {
        self.finished_at.map(|f| (f - self.started_at).max(0))
    }

    /// pending -> running; false when already finished (a cancel won).
    pub fn run(&mut self) -> bool {
        if self.status != Status::Pending {
            return false;
        }
        self.status = Status::Running;
        true
    }

    /// running -> succeeded; ignored once terminal.
    pub fn succeed(&mut self, rows: Rows, profile: Option<Profile>, now: i64) {
        if self.status.is_terminal() {
            return;
        }
        self.row_count = Some(i64::try_from(rows.rows.len()).unwrap_or(i64::MAX));
        self.bytes_read = profile.as_ref().and_then(|p| p.bytes_read);
        self.profile = profile;
        self.result = Some(rows);
        self.status = Status::Succeeded;
        self.finished_at = Some(now);
    }

    /// -> failed; ignored once terminal.
    pub fn fail(&mut self, failure: Failure, profile: Option<Profile>, now: i64) {
        if self.status.is_terminal() {
            return;
        }
        self.error = Some(failure);
        self.profile = profile;
        self.status = Status::Failed;
        self.finished_at = Some(now);
    }

    /// -> cancelled; false when already finished.
    pub fn cancel(&mut self, now: i64) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        self.status = Status::Cancelled;
        self.finished_at = Some(now);
        true
    }

    /// The control plane's copy of this statement.
    pub fn history_entry(&self) -> HistoryEntry {
        HistoryEntry {
            statement_id: self.id,
            account_id: self.origin.account_id,
            workspace_id: self.origin.workspace_id,
            principal: self.origin.principal.clone(),
            compute_id: self.origin.warehouse_id,
            compute_name: self.origin.warehouse_name.clone(),
            source: SOURCE.to_string(),
            statement_kind: self.kind.clone(),
            tables: self.tables.clone(),
            status: self.status.history().to_string(),
            error_class: self.error.as_ref().map(|e| e.error_code.clone()),
            started_at: self.started_at,
            duration_ms: self.duration_ms(),
            rows: self.row_count,
            bytes_read: self.bytes_read,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> StatementRecord {
        let origin = Origin {
            account_id: None,
            workspace_id: Uuid::nil(),
            author: Uuid::nil(),
            principal: "alice".into(),
            warehouse_id: Uuid::max(),
            warehouse_name: "wh".into(),
        };
        let what = Submitted {
            text: "SELECT secret_value".into(),
            kind: "SELECT".into(),
            tables: vec!["c.s.t".into()],
        };
        StatementRecord::accepted(Uuid::nil(), origin, what, 1_000)
    }

    #[test]
    fn terminal_states_are_final() {
        let mut r = record();
        assert!(r.run());
        assert!(!r.run());
        assert!(r.cancel(1_500));
        r.succeed(Rows::default(), None, 2_000);
        r.fail(Failure::new("X", "y"), None, 2_000);
        assert_eq!(r.status, Status::Cancelled);
        assert_eq!(r.duration_ms(), Some(500));
        assert!(!r.cancel(3_000));
    }

    #[test]
    fn the_history_entry_carries_no_text_message_or_rows() {
        let mut r = record();
        r.run();
        r.fail(
            Failure::new("PERMISSION_DENIED", "row 'secret_value' hidden"),
            None,
            1_250,
        );
        let entry = serde_json::to_string(&r.history_entry()).unwrap();
        assert!(!entry.contains("secret_value"), "{entry}");
        assert!(
            entry.contains("\"error_class\":\"PERMISSION_DENIED\""),
            "{entry}"
        );
        assert!(entry.contains("\"status\":\"failed\""));
        assert!(entry.contains("\"duration_ms\":250"));
        let mut pending = record();
        pending.status = Status::Pending;
        assert_eq!(pending.history_entry().status, "running");
    }

    #[test]
    fn success_counts_rows() {
        let mut r = record();
        r.run();
        let rows = Rows {
            columns: vec![("a".into(), "INTEGER".into())],
            rows: vec![vec![Value::from(1)], vec![Value::from(2)]],
            truncated: true,
        };
        r.succeed(rows, None, 1_100);
        assert_eq!(r.row_count, Some(2));
        assert_eq!(r.status, Status::Succeeded);
    }
}
