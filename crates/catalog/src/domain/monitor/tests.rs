use serde_json::json;

use super::sql::{Baseline, RefreshPlan};
use super::*;

fn columns() -> Vec<TableColumn> {
    vec![
        TableColumn::new("ts", "timestamptz"),
        TableColumn::new("amount", "double"),
        TableColumn::new("color", "string"),
        TableColumn::new("Region", "string"),
        TableColumn::new("payload", "binary"),
        TableColumn::new("model", "string"),
        TableColumn::new("pred", "string"),
        TableColumn::new("label", "string"),
        TableColumn::new("latency_ms", "long"),
    ]
}

fn time_series(extra: serde_json::Value) -> MonitorDefinition {
    let mut v = json!({"time_series": {"timestamp_col": "ts", "granularities": ["1 day"]}});
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn problems(def: &MonitorDefinition) -> Vec<String> {
    validate(def, &columns())
        .err()
        .unwrap_or_default()
        .iter()
        .map(Problem::to_error_message)
        .collect()
}

#[test]
fn reads_the_current_schema_and_classifies_columns() {
    let m = json!({"current-schema-id": 1, "schemas": [
        {"schema-id": 0, "fields": [{"id": 1, "name": "old", "type": "int"}]},
        {"schema-id": 1, "fields": [
            {"id": 1, "name": "id", "type": "long"},
            {"id": 2, "name": "price", "type": "decimal(10,2)"},
            {"id": 3, "name": "tags", "type": {"type": "list"}},
            {"id": 4, "name": "day", "type": "date"}
        ]}
    ]});
    let cols = table_columns(Some(&m));
    let kinds: Vec<_> = cols.iter().map(TableColumn::kind).collect();
    assert_eq!(
        kinds,
        [
            Some(ColumnKind::Numeric),
            Some(ColumnKind::Numeric),
            None,
            Some(ColumnKind::Other)
        ]
    );
    assert_eq!(cols[3].time_kind(), Some(TimeKind::Date));
}

// covers("AC-AI17-21")
#[test]
fn a_valid_definition_profiles_every_supported_column_by_default() {
    let checked = validate(&time_series(json!({})), &columns()).unwrap();
    let names: Vec<&str> = checked.columns.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "ts",
            "amount",
            "color",
            "Region",
            "model",
            "pred",
            "label",
            "latency_ms"
        ]
    );
    assert!(matches!(checked.windowing, Windowing::Time { ref column, .. } if column == "ts"));
}

// covers("AC-AI17-21")
#[test]
fn invalid_definitions_name_the_field() {
    for (extra, expected) in invalid_cases() {
        let def = match extra.get("time_series") {
            Some(_) => serde_json::from_value(extra.clone()).unwrap(),
            None => time_series(extra.clone()),
        };
        let found = problems(&def);
        assert!(
            found.iter().any(|p| p.contains(expected)),
            "{extra}: {found:?}"
        );
    }
}

/// (definition fields, a text of the expected problem).
fn invalid_cases() -> Vec<(serde_json::Value, &'static str)> {
    vec![
        (json!({"snapshot": {}}), "give exactly one of"),
        (
            json!({"time_series": {"timestamp_col": "amount", "granularities": ["1 day"]}}),
            "time_series.timestamp_col: amount is double",
        ),
        (
            json!({"time_series": {"timestamp_col": "ts", "granularities": ["2 days"]}}),
            "time_series.granularities[0]",
        ),
        (
            json!({"columns": ["nope"]}),
            "columns[0]: nope is not a column",
        ),
        (
            json!({"columns": ["payload"]}),
            "columns[0]: payload is binary",
        ),
    ]
    .into_iter()
    .chain(expression_cases())
    .collect()
}

/// Cases of slicing expressions and custom metrics.
fn expression_cases() -> Vec<(serde_json::Value, &'static str)> {
    vec![
        (
            json!({"slicing_exprs": ["sum(amount)"]}),
            "slicing_exprs[0]: a slicing expression is row-level",
        ),
        (
            json!({"slicing_exprs": ["(SELECT 1)"]}),
            "slicing_exprs[0]: subqueries are not allowed",
        ),
        (
            json!({"slicing_exprs": ["other.amount > 1"]}),
            "slicing_exprs[0]: other.amount",
        ),
        (
            json!({"slicing_exprs": ["ghost > 1"]}),
            "slicing_exprs[0]: ghost is not a column",
        ),
        (
            json!({"custom_metrics": [{"name": "m", "definition": "amount + 1"}]}),
            "custom_metrics[0]: a custom metric aggregates",
        ),
        (
            json!({"custom_metrics": [{"name": "m", "definition": "max(ai_query('e', color))"}]}),
            "ai_query() is not allowed",
        ),
        (
            json!({"custom_metrics": [{"name": "m", "definition": "max(c.s.f(amount))"}]}),
            "qualified functions",
        ),
        (
            json!({"custom_metrics": [{"name": "Bad Name", "definition": "max(amount)"}]}),
            "custom_metrics[0].name",
        ),
        (
            json!({"custom_metrics": [{"name": "m", "definition": "sum(amount) OVER ()"}]}),
            "window functions",
        ),
        (
            json!({"alerts": [{"metric": "nope", "comparison": "gt", "threshold": 1}]}),
            "alerts[0].metric",
        ),
        (
            json!({"baseline_table_name": "just_a_name"}),
            "baseline_table_name",
        ),
    ]
}

// covers("AC-AI17-21")
#[test]
fn expressions_are_re_rendered_from_their_parse() {
    let def = time_series(json!({
        "slicing_exprs": ["color = 'red' -- trailing comment"],
        "custom_metrics": [{"name": "twice", "definition": "max(amount)*2"}]
    }));
    let checked = validate(&def, &columns()).unwrap();
    assert_eq!(checked.slices[0].1, "color = 'red'");
    assert_eq!(
        checked.custom[0],
        ("twice".to_string(), "max(amount) * 2".to_string())
    );
}

#[test]
fn inference_logs_need_their_model_columns() {
    let def: MonitorDefinition = serde_json::from_value(json!({"inference_log": {
        "timestamp_col": "ts", "granularities": ["1 hour"], "model_id_col": "model",
        "prediction_col": "pred", "label_col": "label", "problem_type": "regression",
        "latency_col": "color"
    }}))
    .unwrap();
    let found = problems(&def);
    assert!(
        found
            .iter()
            .any(|p| p.contains("inference_log.prediction_col: pred is string")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.contains("inference_log.latency_col")),
        "{found:?}"
    );
}

#[test]
fn unknown_fields_are_refused() {
    let raw = json!({"snapshot": {}, "granularity": "1 day"});
    assert!(serde_json::from_value::<MonitorDefinition>(raw).is_err());
}

#[test]
fn statements_merge_into_both_metric_tables() {
    let def = time_series(json!({"baseline_table_name": "c.s.base", "slicing_exprs": ["color"]}));
    let checked = validate(&def, &columns()).unwrap();
    let plan = RefreshPlan {
        alias: "lake",
        table: ("s", "t"),
        profile_table: ("out", "t_profile_metrics"),
        drift_table: ("out", "t_drift_metrics"),
        baseline: Some(Baseline {
            schema: "s".into(),
            table: "base".into(),
            columns: vec![("amount".into(), ColumnKind::Numeric)],
        }),
        checked: &checked,
        refreshed_at: chrono::DateTime::UNIX_EPOCH.naive_utc(),
    };
    let sql = plan.statements();
    assert_eq!(sql.len(), 2);
    assert!(sql[0].starts_with("MERGE INTO \"lake\".\"out\".\"t_profile_metrics\""));
    assert!(sql[1].starts_with("MERGE INTO \"lake\".\"out\".\"t_drift_metrics\""));
    assert!(sql[1].contains("FROM \"lake\".\"s\".\"base\""));
    assert!(sql.iter().all(|s| !s.contains(';')));
}

#[test]
fn metric_tables_have_their_schema() {
    let (p, d) = metric_table_names("orders");
    assert_eq!(
        (p.as_str(), d.as_str()),
        ("orders_profile_metrics", "orders_drift_metrics")
    );
    let schema = iceberg_schema(PROFILE_COLUMNS);
    assert_eq!(schema["fields"][0]["name"], "window_start");
    assert_eq!(
        schema["fields"].as_array().unwrap().len(),
        PROFILE_COLUMNS.len()
    );
    assert_eq!(
        iceberg_schema(DRIFT_COLUMNS)["fields"][7]["name"],
        "drift_type"
    );
}
