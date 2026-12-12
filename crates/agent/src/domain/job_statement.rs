//! A sql job's statement in the data plane's statement log (business-spec
//! insights.query_history, AC-INS-01): each attempt of a kind `sql` job is
//! logged as one finished statement, in the line format the query gateway
//! writes (its StatementRecord: `id`, `origin`, `text`, `kind`, `status`,
//! `error`, `row_count`, times in epoch ms), with id = the job id. The
//! query.history export (`query_history::history_row`) turns the line into
//! the table's row, text included, once the control plane cues the job id.
//! The text stays in the data plane; the control plane records the M1 part
//! from the job's own completion. Pure.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use uuid::Uuid;

use super::job::ClaimedJob;

/// The class of a failed job whose error names no plain engine class.
pub const JOB_FAILED: &str = "JOB_FAILED";

/// How one attempt of a sql job ended, and when (epoch ms).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// `succeeded`, `failed` or `cancelled`.
    pub status: &'static str,
    /// The job's error as reported to the control plane (`<kind>: <class>`).
    pub error: Option<String>,
    pub row_count: Option<i64>,
    pub started_at: i64,
    pub finished_at: i64,
}

/// The statement kind: the SQL's first keyword, upper-case (with the object
/// word for CREATE, DROP and ALTER of a table, schema or view); `UNKNOWN`
/// when it starts with no word. The same rule as the control plane's.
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

/// `Failed: Catalog Error` -> `CATALOG_ERROR`; JOB_FAILED when the error
/// carries no plain class of at most three words. The same rule as the
/// control plane's.
pub fn error_class(error: &str) -> String {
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
    let plain = !upper.is_empty()
        && upper.len() <= 64
        && upper.chars().all(|c| c.is_ascii_uppercase() || c == '_');
    if plain { upper } else { JOB_FAILED.into() }
}

/// The account a job token names (`job:<base64url claims>.<signature>`,
/// claim `acc`). Read, not verified: the token came from the control plane
/// over the agent's own stream, and the account is only a label here.
pub fn token_account(token: &str) -> Option<Uuid> {
    let body = token
        .strip_prefix("job:")
        .unwrap_or(token)
        .split('.')
        .next()?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;
    Uuid::parse_str(claims.get("acc")?.as_str()?).ok()
}

/// The statement-log line of one sql job attempt; None when the job or
/// workspace id is not a UUID (no exporter could match it). M2: the line
/// holds the SQL text and is never printed.
pub fn statement_line(job: &ClaimedJob, attempt: &Attempt) -> Option<String> {
    let id = Uuid::parse_str(&job.job_id).ok()?;
    let workspace = Uuid::parse_str(&job.spec.workspace_id).ok()?;
    let compute = job
        .spec
        .compute
        .as_ref()
        .and_then(|c| Uuid::parse_str(&c.compute_id).ok())
        .unwrap_or_else(Uuid::nil);
    let error = attempt
        .error
        .as_ref()
        .map(|message| json!({ "error_code": error_class(message), "message": message }));
    let line = json!({
        "id": id,
        "origin": {
            "account_id": token_account(job.spec.catalog_token.expose()),
            "workspace_id": workspace,
            "author": Uuid::nil(),
            "principal": job.spec.run_as,
            "warehouse_id": compute,
            "warehouse_name": "",
            "source": "job",
        },
        "text": job.spec.sql,
        "kind": statement_keyword(&job.spec.sql),
        "tables": [],
        "status": attempt.status,
        "error": error,
        "row_count": attempt.row_count,
        "bytes_read": null,
        "profile": null,
        "started_at": attempt.started_at,
        "finished_at": attempt.finished_at,
    });
    Some(line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_never_carry_the_text() {
        assert_eq!(statement_keyword("  select 'secret' from t"), "SELECT");
        assert_eq!(
            statement_keyword("-- note\n/* c */ CREATE TABLE x AS SELECT 1"),
            "CREATE TABLE"
        );
        assert_eq!(statement_keyword("(SELECT 1)"), "SELECT");
        assert_eq!(statement_keyword("create or replace table t"), "CREATE");
        assert_eq!(statement_keyword("'x'"), "UNKNOWN");
        assert_eq!(statement_keyword(""), "UNKNOWN");
    }

    #[test]
    fn error_classes_are_codes_only() {
        assert_eq!(error_class("Failed: Catalog Error"), "CATALOG_ERROR");
        assert_eq!(error_class("Crashed: worker exited"), "WORKER_EXITED");
        assert_eq!(error_class("Failed: value 'x' is bad"), JOB_FAILED);
    }

    #[test]
    fn the_account_comes_from_the_token_claims() {
        let acc = Uuid::new_v4();
        let body = URL_SAFE_NO_PAD.encode(json!({ "acc": acc, "sub": "a" }).to_string());
        assert_eq!(token_account(&format!("job:{body}.sig")), Some(acc));
        assert_eq!(token_account("job:not-base64!.x"), None);
    }
}
