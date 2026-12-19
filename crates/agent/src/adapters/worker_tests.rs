use super::*;

#[test]
fn statements_go_in_as_one_json_array() {
    let input = statements_input(&["SELECT 'it''s'".into(), "SELECT 2".into()]);
    let parsed: Vec<String> = serde_json::from_slice(&input).unwrap();
    assert_eq!(parsed, vec!["SELECT 'it''s'", "SELECT 2"]);
}

#[test]
fn categories_never_carry_values() {
    assert_eq!(
        error_category("job failed: Conversion Error: Could not convert string 'secret' to INT32"),
        "Conversion Error"
    );
    assert_eq!(
        error_category("session step lake failed: HTTP 403"),
        "session step lake failed"
    );
    assert_eq!(error_category("value 'secret' is wrong"), "error");
}

#[test]
fn reduces_rows_to_counts_and_reads_the_export_schema() {
    let mut r = Reduced {
        export: true,
        ..Reduced::default()
    };
    for line in [
        r#"{"stmt":0,"row":{"column_name":"id","column_type":"INTEGER","null":"YES"}}"#,
        r#"{"stmt":1,"row":{"row_count":3}}"#,
        r#"{"stmt":1,"row":{"key":"noddle.change-feed.lsn","value":"0/2A"}}"#,
        r#"{"stmt":2,"row":{"Count":3}}"#,
        r#"{"event":"done","attempts":2}"#,
    ] {
        r.absorb(line);
    }
    assert_eq!(r.schema.len(), 1);
    assert!(r.schema[0].nullable);
    assert_eq!(r.exported_rows, Some(3));
    assert_eq!(r.properties["noddle.change-feed.lsn"], "0/2A");
    assert_eq!(r.attempts, 2);
    assert_eq!(r.row_counts.get(&2), Some(&1));
}

#[test]
fn keeps_the_final_ai_counts_and_nothing_else_of_the_line() {
    let mut r = Reduced::default();
    r.absorb(r#"{"event":"ai_usage","rows":3,"failed_rows":1,"calls":2,"tokens":9}"#);
    let usage = r.ai_final.unwrap();
    assert_eq!((usage.rows, usage.failed_rows, usage.calls), (3, 1, 2));
}

#[test]
fn a_transient_worker_error_keeps_its_kind() {
    let mut r = Reduced::default();
    r.absorb(
        r#"{"event":"error","kind":"transient","message":"job failed: TransactionContext Error: Failed to commit"}"#,
    );
    let e = r.failure();
    assert_eq!(e.kind, WorkerErrorKind::Transient);
    assert_eq!(e.category, "TransactionContext Error");
}
