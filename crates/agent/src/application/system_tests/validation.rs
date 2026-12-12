//! Batches the agent refuses, and what the refusal says (never a value).

use super::{audit_export, columns, small};
use crate::domain::job::SystemExport;
use crate::domain::system::{SystemBatch, SystemExportError};
use serde_json::json;

fn parse_err(spec: &SystemExport) -> SystemExportError {
    SystemBatch::parse(spec).unwrap_err()
}

#[test]
fn malformed_names_types_and_keys_are_refused() {
    let base = small(json!([{"job_id": "a"}]));
    let with = |f: &dyn Fn(&mut SystemExport)| {
        let mut s = base.clone();
        f(&mut s);
        parse_err(&s)
    };
    for table in [
        "audit",
        "a.b.c",
        "access.Audit",
        "access.au dit",
        "\"x\".y",
        "",
    ] {
        assert!(matches!(
            with(&|s| s.table = table.into()),
            SystemExportError::BadTable(_)
        ));
    }
    assert_eq!(
        with(&|s| s.table = "x;drop.y".into()),
        SystemExportError::BadTable("<not a plain name>.y".into())
    );
    assert_eq!(with(&|s| s.columns.clear()), SystemExportError::NoColumns);
    assert_eq!(
        with(&|s| s.columns[1].name = "a\"b".into()),
        SystemExportError::BadColumnName("<not a plain name>".into())
    );
    assert_eq!(
        with(&|s| s.columns[1].name = "job_id".into()),
        SystemExportError::DuplicateColumn("job_id".into())
    );
    assert_eq!(
        with(&|s| s.columns[2].column_type = "decimal".into()),
        SystemExportError::BadType {
            column: "n".into(),
            kind: "decimal".into()
        }
    );
    assert_eq!(with(&|s| s.key_columns.clear()), SystemExportError::NoKey);
    assert_eq!(
        with(&|s| s.key_columns = vec!["nope".into()]),
        SystemExportError::UnknownKey("nope".into())
    );
    assert_eq!(
        with(&|s| s.key_columns = vec!["job_id".into(), "job_id".into()]),
        SystemExportError::DuplicateKey("job_id".into())
    );
}

const SECRET: &str = "s3cr3t-value";

fn refused(cases: Vec<(serde_json::Value, SystemExportError)>) {
    for (rows, expected) in cases {
        let err = parse_err(&small(rows));
        assert!(!err.to_string().contains(SECRET), "{err}");
        assert_eq!(err, expected);
    }
}

#[test]
fn malformed_rows_are_refused_without_echoing_values() {
    refused(vec![
        (json!([]), SystemExportError::NotRows),
        (json!({"job_id": SECRET}), SystemExportError::NotRows),
        (json!([SECRET]), SystemExportError::RowNotObject(0)),
        (
            json!([{"job_id": "a"}, {"job_id": "b", "extra": SECRET}]),
            SystemExportError::UnknownField {
                row: 1,
                field: "extra".into(),
            },
        ),
        (
            json!([{"attempt": 1}]),
            SystemExportError::NullKey {
                row: 0,
                column: "job_id".into(),
            },
        ),
    ]);
    let mut bad_json = small(json!([]));
    bad_json.rows_json = format!("[{{\"job_id\": \"{SECRET}\"");
    let err = parse_err(&bad_json);
    assert!(matches!(err, SystemExportError::BadJson { .. }));
    assert!(!err.to_string().contains(SECRET));
    let odd_field = small(json!([{"job_id": "a", "x'; DROP": 1}]));
    assert_eq!(
        parse_err(&odd_field),
        SystemExportError::UnknownField {
            row: 0,
            field: "<not a plain name>".into()
        }
    );
}

#[test]
fn values_of_the_wrong_type_are_refused_without_echoing_them() {
    refused(vec![
        (
            json!([{"job_id": "a", "attempt": SECRET}]),
            SystemExportError::BadValue {
                row: 0,
                column: "attempt".into(),
                expected: "a JSON integer within 32 bits",
            },
        ),
        (
            json!([{"job_id": "a", "attempt": 3_000_000_000_i64}]),
            SystemExportError::BadValue {
                row: 0,
                column: "attempt".into(),
                expected: "a JSON integer within 32 bits",
            },
        ),
        (
            json!([{"job_id": "a", "n": 1.5}]),
            SystemExportError::BadValue {
                row: 0,
                column: "n".into(),
                expected: "a JSON integer within 64 bits",
            },
        ),
        (
            json!([{"job_id": 7}]),
            SystemExportError::BadValue {
                row: 0,
                column: "job_id".into(),
                expected: "a JSON string without NUL characters",
            },
        ),
        (
            json!([{"job_id": "a\u{0}b"}]),
            SystemExportError::BadValue {
                row: 0,
                column: "job_id".into(),
                expected: "a JSON string without NUL characters",
            },
        ),
    ]);
}

#[test]
fn typed_values_are_checked_per_type() {
    let spec = SystemExport {
        table: "s.t".into(),
        columns: columns(&[("id", "string"), ("ok", "boolean"), ("at", "timestamp")]),
        key_columns: vec!["id".into()],
        rows_json: json!([{"id": "a", "ok": "true"}]).to_string(),
    };
    assert!(matches!(
        parse_err(&spec),
        SystemExportError::BadValue {
            expected: "a JSON boolean",
            ..
        }
    ));
    for at in [
        json!("2026-12-11"),
        json!("yesterday"),
        json!(1_765_000_000),
    ] {
        let mut s = spec.clone();
        s.rows_json = json!([{"id": "a", "at": at}]).to_string();
        assert!(matches!(
            parse_err(&s),
            SystemExportError::BadValue {
                expected: "an RFC 3339 timestamp string",
                ..
            }
        ));
    }
    let mut ok = spec.clone();
    ok.rows_json =
        json!([{"id": "a", "ok": true, "at": "2026-01-02T03:04:05.123456789-01:30"}]).to_string();
    let merge = &SystemBatch::parse(&ok)
        .unwrap()
        .statements("lake")
        .pop()
        .unwrap();
    assert!(merge.contains(
        "(CAST('a' AS VARCHAR), CAST(true AS BOOLEAN), CAST('2026-01-02 04:34:05.123456+00' AS TIMESTAMPTZ))"
    ));
}

#[test]
fn rows_json_never_prints() {
    let export = audit_export();
    let shown = format!("{export:?} {:?}", SystemBatch::parse(&export).unwrap());
    assert!(
        !shown.contains("alice") && !shown.contains("o'neil"),
        "{shown}"
    );
}
