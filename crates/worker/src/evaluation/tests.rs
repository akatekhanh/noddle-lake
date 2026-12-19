use super::*;

fn spec() -> EvalSpec {
    EvalSpec::parse(
        &json!({
            "version": 1, "run_id": "r1", "dataset_table": "main.eval.qa",
            "results_table": "main.eval.qa_eval_0b7f3c2e",
            "columns": ["request", "expected_facts"], "candidate_endpoint": "agent",
            "judge_endpoint": "judge", "max_rows": 9000,
            "scorers": [{"type": "correctness", "name": "correctness"},
                        {"type": "contains", "name": "has_total", "value": "total"},
                        {"type": "safety", "name": "Bad Name"}]
        })
        .to_string(),
    )
    .unwrap()
}

#[test]
fn the_spec_names_tables_and_scorer_columns() {
    let s = spec();
    assert_eq!(s.scorer_names(), vec!["correctness", "has_total"]);
    let sql = select_sql("lake", &s).unwrap();
    assert!(sql.contains("FROM \"lake\".\"eval\".\"qa\""), "{sql}");
    assert!(
        sql.contains("\"expected_facts\"") && !sql.contains("guidelines"),
        "{sql}"
    );
    assert!(sql.ends_with("LIMIT 5000"), "{sql}");
    let ddl = create_sql("lake", &s).unwrap();
    assert!(ddl.starts_with("CREATE TABLE IF NOT EXISTS \"lake\".\"eval\".\"qa_eval_0b7f3c2e\""));
    assert!(ddl.contains("\"has_total_passed\" BOOLEAN") && !ddl.contains("Bad Name"));
    assert!(EvalSpec::parse("{}").is_err());
    assert!(table_in("lake", "nodots").is_err());
}

#[test]
fn rows_become_examples() {
    let mut row = Map::new();
    row.insert("request".into(), json!("total?"));
    row.insert("expected_facts".into(), json!("[\"42\", \"up 5%\"]"));
    row.insert("guidelines".into(), json!("Be brief.\nName the unit."));
    let e = example(&row).unwrap();
    assert_eq!(e["expected_facts"], json!(["42", "up 5%"]));
    assert_eq!(e["guidelines"], json!(["Be brief.", "Name the unit."]));
    row.insert("request".into(), json!("  "));
    assert!(example(&row).is_none());
}

#[test]
fn results_are_rows_and_the_summary_is_counts_only() {
    let s = spec();
    let ok = Scored {
        row_number: 1,
        example: json!({"request": "it's total?"}),
        result: Ok(
            json!({"response": "SECRET-ANSWER total 42", "latency_ms": 12,
            "input_tokens": 3, "output_tokens": 4, "trace_id": "t1",
            "scores": [{"scorer": "correctness", "passed": true, "rationale": "RATIONALE"},
                       {"scorer": "has_total", "passed": null}]}),
        ),
    };
    let failed = Scored {
        row_number: 2,
        example: json!({"request": "q"}),
        result: Err("the scoring call failed: HTTP 503".into()),
    };
    let insert = insert_sql("lake", &s, &[ok.clone(), failed.clone()]).unwrap();
    assert!(insert.contains("'it''s total?'") && insert.contains("true, 'RATIONALE', NULL, NULL"));
    assert!(insert.contains("'the scoring call failed: HTTP 503'"));
    let sum = summary(&s, &[ok, failed]);
    assert_eq!(sum["rows"], 2);
    assert_eq!(sum["failed_rows"], 1);
    assert_eq!(
        sum["scorers"]["correctness"],
        json!({"passed": 1, "failed": 0, "skipped": 0})
    );
    assert_eq!(sum["scorers"]["has_total"]["skipped"], 1);
    let text = sum.to_string();
    for secret in ["SECRET-ANSWER", "RATIONALE", "total?"] {
        assert!(!text.contains(secret), "{secret}");
    }
}
