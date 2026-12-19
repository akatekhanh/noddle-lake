use serde_json::{Value, json};

use super::*;

pub(crate) fn sample() -> Value {
    json!({
        "title": "  Sales questions ",
        "description": "Orders and revenue",
        "assets": [
            {"type": "table", "full_name": "main.sales.orders"},
            {"type": "metric_view", "full_name": "main.sales.revenue"}
        ],
        "instructions": "Fiscal year starts in April.",
        "trusted_queries": [{
            "question": "Revenue by region",
            "sql": "SELECT region, MEASURE(total) FROM main.sales.revenue WHERE year = :year GROUP BY 1",
            "parameters": [{"name": "year", "type": "number", "default": "2026"}]
        }],
        "sample_questions": ["Top customers?"],
        "benchmarks": [{"question": "How many orders?", "expected_sql": "SELECT count(*) FROM main.sales.orders"}]
    })
}

fn refused(raw: Value) -> String {
    match Definition::parse(raw) {
        Err(DomainError::Invalid(m)) => m,
        other => panic!("expected INVALID_PARAMETER_VALUE, got {other:?}"),
    }
}

#[test]
fn a_definition_parses_trimmed() {
    let d = Definition::parse(sample()).unwrap();
    assert_eq!(d.title, "Sales questions");
    assert_eq!(d.assets[1].kind, AssetType::MetricView);
    assert_eq!(d.trusted_queries[0].parameters[0].kind, ParamType::Number);
    let bare = Definition::parse(json!({"title": "x", "chat_endpoint": "  "})).unwrap();
    assert_eq!(bare.chat_endpoint, None, "blank optional text is dropped");
}

#[test]
fn bad_definitions_are_refused_with_their_path() {
    let mut raw = sample();
    raw["assets"][0]["full_name"] = json!("orders");
    assert!(refused(raw).contains("assets[0].full_name"));
    let mut raw = sample();
    raw["assets"][1]["full_name"] = json!("MAIN.sales.orders");
    assert!(refused(raw).contains("repeats"));
    let mut raw = sample();
    raw["trusted_queries"][0]["parameters"][0]["name"] = json!("1x");
    assert!(refused(raw).contains("identifier"));
    let mut raw = sample();
    raw["trusted_queries"][0]["sql"] = json!("SELECT :years");
    assert!(refused(raw).contains("does not name parameter :year"));
    let mut raw = sample();
    raw["benchmarks"][0]["expected_sql"] = json!(" ");
    assert!(refused(raw).contains("benchmarks[0].expected_sql"));
    assert!(refused(json!({"title": ""})).contains("title"));
    assert!(refused(json!({"title": "x", "extra": 1})).contains("malformed"));
    let many: Vec<Value> = (0..31)
        .map(|i| json!({"type": "table", "full_name": format!("a.b.t{i}")}))
        .collect();
    assert!(refused(json!({"title": "x", "assets": many})).contains("at most 30"));
}

#[test]
fn curation_is_hidden_below_can_edit() {
    let d = Definition::parse(sample()).unwrap();
    let s = QaSpace {
        id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
        owner: "ann".into(),
        definition: d,
        created_at: Utc::now(),
        created_by: "ann".into(),
        updated_at: Utc::now(),
        updated_by: "ann".into(),
    };
    let seen = s.definition_for(Some(QaSpaceLevel::CanRun));
    assert!(seen.instructions.is_none() && seen.trusted_queries.is_empty());
    assert!(seen.benchmarks.is_empty());
    assert_eq!(seen.assets.len(), 2, "assets and samples stay visible");
    assert_eq!(seen.sample_questions.len(), 1);
    let edit = s.definition_for(Some(QaSpaceLevel::CanEdit));
    assert_eq!(edit, s.definition);
    let key = QaSpaceKey::of(&s);
    assert_eq!(QaSpaceKey::decode(&key.encode()).unwrap(), key);
}
