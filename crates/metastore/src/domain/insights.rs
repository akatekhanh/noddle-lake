//! Query history as the control plane keeps it (business-spec
//! insights.query_history, openapi QueryHistoryEntry): the M1 part only -
//! who, which compute, the statement's kind, the tables read, timings, rows,
//! bytes, status and an error class. Never the text, the rows, an error
//! message or a profile: those stay in the data plane (P-BOUNDARY-01).

use std::collections::BTreeSet;

use uuid::Uuid;

use lake_kernel::domain::DomainError;

pub const STATUSES: [&str; 4] = ["running", "succeeded", "failed", "cancelled"];
pub const SOURCES: [&str; 5] = ["sql_editor", "job", "workflow", "dashboard", "api"];
/// Most entries one report may carry.
pub const MAX_REPORT: usize = 100;
/// Entries per listQueryHistory page.
pub const PAGE_SIZE: usize = 100;

/// One statement's M1 record; times are epoch milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryHistoryEntry {
    pub statement_id: Uuid,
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

fn invalid(what: &str) -> DomainError {
    DomainError::Invalid(format!("query history entry: {what}"))
}

/// A short upper-case word list (`SELECT`, `CREATE TABLE`, `PERMISSION_DENIED`).
fn is_word_list(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c == '_' || c == ' ')
}

/// `catalog.schema.table`, nothing that could carry statement text.
fn is_table_name(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && s.len() <= 765
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '$')
        })
}

impl QueryHistoryEntry {
    /// Refuse anything that is not M1-shaped: a report is the data plane's
    /// word, so the control plane keeps only what fits the shape.
    pub fn validate(&self) -> Result<(), DomainError> {
        if !STATUSES.contains(&self.status.as_str()) {
            return Err(invalid("unknown status"));
        }
        if !SOURCES.contains(&self.source.as_str()) {
            return Err(invalid("unknown source"));
        }
        if !is_word_list(&self.statement_kind, 32) {
            return Err(invalid("statement_kind must be a statement keyword"));
        }
        if let Some(class) = &self.error_class
            && !is_word_list(class, 64)
        {
            return Err(invalid("error_class must be an error code"));
        }
        if self.tables.len() > 256 || !self.tables.iter().all(|t| is_table_name(t)) {
            return Err(invalid("tables must be catalog.schema.table names"));
        }
        if self.principal.is_empty() || self.principal.len() > 255 || self.compute_name.len() > 255
        {
            return Err(invalid("principal or compute name too long"));
        }
        let negative = [self.duration_ms, self.rows, self.bytes_read]
            .iter()
            .any(|v| v.is_some_and(|n| n < 0));
        if negative || self.started_at < 0 {
            return Err(invalid("negative times or counts"));
        }
        Ok(())
    }

    /// History visibility (business-spec insights.query_history): a member
    /// sees their own statements; CAN_MONITOR on a compute adds everyone's
    /// on it.
    pub fn visible_to(&self, caller: &str, monitored: &BTreeSet<Uuid>) -> bool {
        self.principal == caller || monitored.contains(&self.compute_id)
    }
}

/// The `source` of a job statement's entry.
pub const SOURCE_JOB: &str = "job";
/// The `source` of a workflow task's statement.
pub const SOURCE_WORKFLOW: &str = "workflow";
/// The class of a failed job whose error names no engine error class.
pub const JOB_FAILED: &str = "JOB_FAILED";

/// The statement kind of a SQL text: its first keyword, upper-case (with
/// the object word for CREATE, DROP and ALTER of a table, schema or view),
/// never anything else of the text. `UNKNOWN` when it starts with no word.
pub fn statement_keyword(sql: &str) -> String {
    let words = leading_words(sql);
    let Some(first) = words.first() else {
        return "UNKNOWN".into();
    };
    let objects = ["TABLE", "SCHEMA", "VIEW"];
    match words.get(1) {
        Some(second)
            if matches!(first.as_str(), "CREATE" | "DROP" | "ALTER")
                && objects.contains(&second.as_str()) =>
        {
            format!("{first} {second}")
        }
        _ => first.clone(),
    }
}

/// Up to two leading words of `sql`, after whitespace, comments and `(`.
fn leading_words(sql: &str) -> Vec<String> {
    let mut rest = sql;
    let mut words = Vec::new();
    while words.len() < 2 {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        if let Some(after) = rest.strip_prefix("--") {
            rest = after.split_once('\n').map_or("", |(_, r)| r);
            continue;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            rest = after.split_once("*/").map_or("", |(_, r)| r);
            continue;
        }
        let end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        if end == 0 || end > 20 {
            break;
        }
        words.push(rest[..end].to_ascii_uppercase());
        rest = &rest[end..];
    }
    words
}

/// The error class of a job's error (`<kind>: <engine class>`, e.g.
/// `Failed: Catalog Error` becomes `CATALOG_ERROR`; an expired last lease
/// is LEASE_EXPIRED); JOB_FAILED when the error carries no plain class of
/// at most three words. Never the message itself.
pub fn job_error_class(error: &str) -> String {
    if error.starts_with("lease of agent ") {
        return "LEASE_EXPIRED".into();
    }
    let class = error.rsplit_once(": ").map_or(error, |(_, c)| c).trim();
    if class.split_whitespace().count() > 3 {
        return JOB_FAILED.into();
    }
    let upper: String = class
        .chars()
        .map(|c| match c {
            ' ' | '-' => '_',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    if is_word_list(&upper, 64) && !upper.contains(' ') {
        upper
    } else {
        JOB_FAILED.into()
    }
}

/// listQueryHistory's filters; times are epoch ms (start inclusive, end exclusive).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    pub compute_id: Option<Uuid>,
    pub principal: Option<String>,
    pub status: Option<String>,
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub min_duration_ms: Option<i64>,
}

impl HistoryFilter {
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Some(s) = &self.status
            && !STATUSES.contains(&s.as_str())
        {
            return Err(DomainError::Invalid(format!(
                "status must be one of {}",
                STATUSES.join(", ")
            )));
        }
        Ok(())
    }
}

/// Position in the newest-first listing: (started_at, statement_id).
pub type HistoryKey = (i64, Uuid);

/// `<started_at>.<statement_id>` page token.
pub fn encode_key(key: HistoryKey) -> String {
    format!("{}.{}", key.0, key.1)
}

pub fn decode_key(token: &str) -> Result<HistoryKey, DomainError> {
    let bad = || DomainError::Invalid("INVALID_PARAMETER_VALUE: malformed page_token".into());
    let (at, id) = token.split_once('.').ok_or_else(bad)?;
    Ok((
        at.parse().map_err(|_| bad())?,
        Uuid::parse_str(id).map_err(|_| bad())?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> QueryHistoryEntry {
        QueryHistoryEntry {
            statement_id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
            principal: "alice".into(),
            compute_id: Uuid::new_v4(),
            compute_name: "wh".into(),
            source: "sql_editor".into(),
            statement_kind: "SELECT".into(),
            tables: vec!["main.sales.orders".into()],
            status: "succeeded".into(),
            error_class: None,
            started_at: 1,
            duration_ms: Some(5),
            rows: Some(1),
            bytes_read: None,
        }
    }

    #[test]
    fn only_m1_shaped_entries_are_kept() {
        assert!(entry().validate().is_ok());
        let mut e = entry();
        e.statement_kind = "SELECT * FROM secret".into();
        assert!(e.validate().is_err(), "text never passes as a kind");
        let mut e = entry();
        e.error_class = Some("Catalog Error: table x".into());
        assert!(e.validate().is_err(), "messages never pass as a class");
        let mut e = entry();
        e.tables = vec!["select 1".into()];
        assert!(e.validate().is_err());
        let mut e = entry();
        e.status = "pending".into();
        assert!(e.validate().is_err());
    }

    #[test]
    fn members_see_their_own_and_monitors_everyone_on_the_compute() {
        let e = entry();
        assert!(e.visible_to("alice", &BTreeSet::new()));
        assert!(!e.visible_to("bob", &BTreeSet::new()));
        assert!(e.visible_to("bob", &BTreeSet::from([e.compute_id])));
        assert!(!e.visible_to("bob", &BTreeSet::from([Uuid::new_v4()])));
    }

    #[test]
    fn page_keys_round_trip() {
        let k = (42, Uuid::new_v4());
        assert_eq!(decode_key(&encode_key(k)).unwrap(), k);
        assert!(decode_key("x").is_err());
        assert!(
            HistoryFilter {
                status: Some("pending".into()),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
