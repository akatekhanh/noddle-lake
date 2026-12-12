//! System-table exports (business-spec system_catalog, agent.proto
//! SystemExport): validation, the rendered SQL, and the executor's handling
//! of the job kind, against an in-memory worker fake. Validation cases are
//! in `validation`, the executor's in `executor`.

mod executor;
mod gateway;
mod history;
mod validation;

use crate::domain::job::{SystemColumn, SystemExport};
use crate::domain::system::SystemBatch;
use serde_json::json;

const AUDIT_COLUMNS: &[(&str, &str)] = &[
    ("event_id", "string"),
    ("event_time", "timestamp"),
    ("account_id", "string"),
    ("workspace_id", "string"),
    ("principal", "string"),
    ("internal", "boolean"),
    ("job_id", "string"),
    ("source_address", "string"),
    ("user_agent", "string"),
    ("service", "string"),
    ("action", "string"),
    ("method", "string"),
    ("path", "string"),
    ("status_code", "int"),
    ("error_code", "string"),
    ("request_params", "string"),
];

fn columns(spec: &[(&str, &str)]) -> Vec<SystemColumn> {
    spec.iter()
        .map(|(name, kind)| SystemColumn {
            name: (*name).into(),
            column_type: (*kind).into(),
        })
        .collect()
}

fn audit_rows() -> serde_json::Value {
    json!([
        {
            "event_id": "e1", "event_time": "2026-12-11T10:00:00Z", "account_id": "acc-1",
            "principal": "alice", "internal": false, "source_address": "192.0.2.10",
            "user_agent": "curl/8", "service": "catalogs", "action": "createCatalog",
            "method": "POST", "path": "/api/2.1/unity-catalog/catalogs", "status_code": 200,
            "request_params": "{\"name\":\"o'neil\"}"
        },
        {
            "event_id": "e2", "event_time": "2026-12-11T12:30:00.5+02:00", "account_id": "acc-1",
            "workspace_id": "ws-1", "principal": "bob", "internal": true, "job_id": "j9",
            "source_address": null, "user_agent": "lake-worker", "service": "tables",
            "action": "getTable", "method": "GET", "path": "/api/2.1/unity-catalog/tables/x",
            "status_code": 403, "error_code": "PERMISSION_DENIED", "request_params": null
        }
    ])
}

fn audit_export() -> SystemExport {
    SystemExport {
        table: "access.audit".into(),
        columns: columns(AUDIT_COLUMNS),
        key_columns: vec!["event_id".into()],
        rows_json: audit_rows().to_string(),
    }
}

/// A small table for the validation cases.
fn small(rows: serde_json::Value) -> SystemExport {
    SystemExport {
        table: "lakeflow.job_runs".into(),
        columns: columns(&[("job_id", "string"), ("attempt", "int"), ("n", "long")]),
        key_columns: vec!["job_id".into()],
        rows_json: rows.to_string(),
    }
}

const GOLDEN_MERGE: &str = "MERGE INTO \"lake\".\"access\".\"audit\" AS target USING (VALUES \
(CAST('e1' AS VARCHAR), CAST('2026-12-11 10:00:00.000000+00' AS TIMESTAMPTZ), CAST('acc-1' AS VARCHAR), \
CAST(NULL AS VARCHAR), CAST('alice' AS VARCHAR), CAST(false AS BOOLEAN), CAST(NULL AS VARCHAR), \
CAST('192.0.2.10' AS VARCHAR), CAST('curl/8' AS VARCHAR), CAST('catalogs' AS VARCHAR), \
CAST('createCatalog' AS VARCHAR), CAST('POST' AS VARCHAR), CAST('/api/2.1/unity-catalog/catalogs' AS VARCHAR), \
CAST(200 AS INTEGER), CAST(NULL AS VARCHAR), CAST('{\"name\":\"o''neil\"}' AS VARCHAR)), \
(CAST('e2' AS VARCHAR), CAST('2026-12-11 10:30:00.500000+00' AS TIMESTAMPTZ), CAST('acc-1' AS VARCHAR), \
CAST('ws-1' AS VARCHAR), CAST('bob' AS VARCHAR), CAST(true AS BOOLEAN), CAST('j9' AS VARCHAR), \
CAST(NULL AS VARCHAR), CAST('lake-worker' AS VARCHAR), CAST('tables' AS VARCHAR), \
CAST('getTable' AS VARCHAR), CAST('GET' AS VARCHAR), CAST('/api/2.1/unity-catalog/tables/x' AS VARCHAR), \
CAST(403 AS INTEGER), CAST('PERMISSION_DENIED' AS VARCHAR), CAST(NULL AS VARCHAR))) \
AS src(\"event_id\", \"event_time\", \"account_id\", \"workspace_id\", \"principal\", \"internal\", \
\"job_id\", \"source_address\", \"user_agent\", \"service\", \"action\", \"method\", \"path\", \
\"status_code\", \"error_code\", \"request_params\") ON target.\"event_id\" = src.\"event_id\" \
WHEN MATCHED AND (target.\"event_time\" IS DISTINCT FROM src.\"event_time\" OR \
target.\"account_id\" IS DISTINCT FROM src.\"account_id\" OR target.\"workspace_id\" IS DISTINCT FROM src.\"workspace_id\" OR \
target.\"principal\" IS DISTINCT FROM src.\"principal\" OR target.\"internal\" IS DISTINCT FROM src.\"internal\" OR \
target.\"job_id\" IS DISTINCT FROM src.\"job_id\" OR target.\"source_address\" IS DISTINCT FROM src.\"source_address\" OR \
target.\"user_agent\" IS DISTINCT FROM src.\"user_agent\" OR target.\"service\" IS DISTINCT FROM src.\"service\" OR \
target.\"action\" IS DISTINCT FROM src.\"action\" OR target.\"method\" IS DISTINCT FROM src.\"method\" OR \
target.\"path\" IS DISTINCT FROM src.\"path\" OR target.\"status_code\" IS DISTINCT FROM src.\"status_code\" OR \
target.\"error_code\" IS DISTINCT FROM src.\"error_code\" OR target.\"request_params\" IS DISTINCT FROM src.\"request_params\") \
THEN UPDATE SET \"event_time\" = src.\"event_time\", \"account_id\" = src.\"account_id\", \
\"workspace_id\" = src.\"workspace_id\", \"principal\" = src.\"principal\", \"internal\" = src.\"internal\", \
\"job_id\" = src.\"job_id\", \"source_address\" = src.\"source_address\", \"user_agent\" = src.\"user_agent\", \
\"service\" = src.\"service\", \"action\" = src.\"action\", \"method\" = src.\"method\", \"path\" = src.\"path\", \
\"status_code\" = src.\"status_code\", \"error_code\" = src.\"error_code\", \"request_params\" = src.\"request_params\" \
WHEN NOT MATCHED THEN INSERT (\"event_id\", \"event_time\", \"account_id\", \"workspace_id\", \"principal\", \
\"internal\", \"job_id\", \"source_address\", \"user_agent\", \"service\", \"action\", \"method\", \"path\", \
\"status_code\", \"error_code\", \"request_params\") VALUES (src.\"event_id\", src.\"event_time\", \
src.\"account_id\", src.\"workspace_id\", src.\"principal\", src.\"internal\", src.\"job_id\", \
src.\"source_address\", src.\"user_agent\", src.\"service\", src.\"action\", src.\"method\", src.\"path\", \
src.\"status_code\", src.\"error_code\", src.\"request_params\")";

#[test]
fn renders_schema_table_and_one_merge_for_an_audit_batch() {
    let batch = SystemBatch::parse(&audit_export()).unwrap();
    let sql = batch.statements("lake");
    assert_eq!(sql.len(), 3 + 15, "one ADD COLUMN per non-key column");
    assert_eq!(sql[0], "CREATE SCHEMA IF NOT EXISTS \"lake\".\"access\"");
    assert_eq!(
        sql[1],
        "CREATE TABLE IF NOT EXISTS \"lake\".\"access\".\"audit\" (\"event_id\" VARCHAR, \
         \"event_time\" TIMESTAMPTZ, \"account_id\" VARCHAR, \"workspace_id\" VARCHAR, \
         \"principal\" VARCHAR, \"internal\" BOOLEAN, \"job_id\" VARCHAR, \"source_address\" VARCHAR, \
         \"user_agent\" VARCHAR, \"service\" VARCHAR, \"action\" VARCHAR, \"method\" VARCHAR, \
         \"path\" VARCHAR, \"status_code\" INTEGER, \"error_code\" VARCHAR, \"request_params\" VARCHAR)"
    );
    assert_eq!(
        sql[2],
        "ALTER TABLE \"lake\".\"access\".\"audit\" ADD COLUMN IF NOT EXISTS \"event_time\" TIMESTAMPTZ"
    );
    assert_eq!(
        sql[16],
        "ALTER TABLE \"lake\".\"access\".\"audit\" ADD COLUMN IF NOT EXISTS \"request_params\" VARCHAR"
    );
    assert!(
        !sql.iter()
            .any(|s| s.contains("ADD COLUMN IF NOT EXISTS \"event_id\"")),
        "never the key"
    );
    assert_eq!(sql[17], GOLDEN_MERGE);
    assert_eq!(batch.table_name(), "access.audit");
    assert_eq!(batch.row_count(), 2);
}

#[test]
fn a_replay_renders_the_same_statements_and_updates_only_changed_rows() {
    let first = SystemBatch::parse(&audit_export())
        .unwrap()
        .statements("lake");
    let again = SystemBatch::parse(&audit_export())
        .unwrap()
        .statements("lake");
    assert_eq!(first, again);
    // Idempotent DDL, and the only write to matched rows is guarded by a
    // difference, so the second run of the same rows changes nothing.
    let (merge, ddl) = first.split_last().unwrap();
    assert!(ddl.iter().all(|s| s.contains("IF NOT EXISTS")));
    assert!(merge.contains("WHEN MATCHED AND (target.\"event_time\" IS DISTINCT FROM"));
    assert!(!merge.contains("DELETE"));
    assert_eq!(merge.matches("WHEN ").count(), 2);
}

#[test]
fn a_key_only_table_merges_without_an_update_clause() {
    let spec = SystemExport {
        table: "s.t".into(),
        columns: columns(&[("id", "long")]),
        key_columns: vec!["id".into()],
        rows_json: "[{\"id\": -9223372036854775808}]".into(),
    };
    let sql = SystemBatch::parse(&spec).unwrap().statements("lake");
    assert_eq!(
        sql[2],
        "MERGE INTO \"lake\".\"s\".\"t\" AS target USING (VALUES (CAST(-9223372036854775808 AS BIGINT))) \
         AS src(\"id\") ON target.\"id\" = src.\"id\" WHEN NOT MATCHED THEN INSERT (\"id\") VALUES (src.\"id\")"
    );
}

#[test]
fn a_later_row_with_the_same_key_replaces_the_earlier_one() {
    let spec = small(json!([
        {"job_id": "a", "attempt": 1},
        {"job_id": "b", "attempt": 1},
        {"job_id": "a", "attempt": 2}
    ]));
    let batch = SystemBatch::parse(&spec).unwrap();
    assert_eq!(batch.row_count(), 2);
    let merge = &batch.statements("lake").pop().unwrap();
    assert!(merge.contains("(CAST('a' AS VARCHAR), CAST(2 AS INTEGER), CAST(NULL AS BIGINT))"));
    assert_eq!(merge.matches("(CAST('").count(), 2, "one row per key");
    assert!(merge.contains("(VALUES (CAST('a' AS VARCHAR), CAST(2 AS INTEGER)"));
}

/// The SQL with every string literal replaced by `?`, honouring doubled
/// quotes: what DuckDB parses as code rather than data.
fn skeleton(sql: &str) -> String {
    let mut out = String::new();
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\'' {
            out.push(c);
            continue;
        }
        loop {
            match chars.next() {
                Some('\'') if chars.peek() == Some(&'\'') => {
                    chars.next();
                }
                Some('\'') | None => break,
                Some(_) => {}
            }
        }
        out.push('?');
    }
    out
}

#[test]
fn hostile_strings_stay_inside_their_literals() {
    let long = "x'".repeat(100_000);
    let hostile = [
        "'); DROP TABLE lake.access.audit; --",
        "it''s \\' \\\\ back\\slash\\",
        "unicode: \u{00e9}\u{4e2d}\u{1f600} \u{202e}rtl \u{2028}sep",
        "multi\nline\r\n\ttab $$ dollar $$ \"double\" ; -- /* c */",
        long.as_str(),
    ];
    let benign = small(json!([{"job_id": "plain", "attempt": 1}]));
    let expected = skeleton(
        &SystemBatch::parse(&benign)
            .unwrap()
            .statements("lake")
            .pop()
            .unwrap(),
    );
    for text in hostile {
        let spec = small(json!([{"job_id": text, "attempt": 1}]));
        let merge = &SystemBatch::parse(&spec)
            .unwrap()
            .statements("lake")
            .pop()
            .unwrap();
        assert_eq!(skeleton(merge), expected, "escaped {:.40}", text);
        let quoted = format!("CAST('{}' AS VARCHAR)", text.replace('\'', "''"));
        assert!(merge.contains(&quoted));
    }
}
