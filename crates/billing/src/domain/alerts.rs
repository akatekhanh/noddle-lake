//! Billing alerts the account console shows its admins: budget
//! thresholds, dunning reminders, trial ending. Each has a dedupe key, so
//! the periodic pass raises it once.

use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    Budget,
    Dunning,
    Trial,
    Payment,
}

impl AlertKind {
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::Budget => "budget",
            AlertKind::Dunning => "dunning",
            AlertKind::Trial => "trial",
            AlertKind::Payment => "payment",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [
            AlertKind::Budget,
            AlertKind::Dunning,
            AlertKind::Trial,
            AlertKind::Payment,
        ]
        .into_iter()
        .find(|k| k.as_str() == raw)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Critical => "critical",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        [Severity::Info, Severity::Warning, Severity::Critical]
            .into_iter()
            .find(|s| s.as_str() == raw)
    }
}

/// One alert to an account's admins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub id: Uuid,
    pub account_id: Uuid,
    pub kind: AlertKind,
    pub severity: Severity,
    pub message: String,
    /// Unique: the same condition never alerts twice.
    pub dedupe_key: String,
    pub created_at: DateTime<Utc>,
}
