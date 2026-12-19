//! The quality monitor refresh SQL (lake-catalog domain::monitor::sql) on
//! an in-memory DuckDB of the version the worker bundles: on small
//! fixtures every profile and drift metric equals its hand computation, a
//! repeated refresh writes nothing, and a later refresh recomputes only the
//! latest written window onward.

// Test helpers outside #[test] functions unwrap too.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{NaiveDate, NaiveDateTime};
use duckdb::Connection;
use lake_catalog::domain::monitor::sql::{Baseline, RefreshPlan, create_metric_tables};
use lake_catalog::domain::monitor::{
    Checked, ColumnKind, MonitorDefinition, TableColumn, validate,
};
use serde_json::{Value, json};

const EPS: f64 = 1e-9;

fn at(day: u32, hour: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 1, day)
        .unwrap()
        .and_hms_opt(hour, 0, 0)
        .unwrap()
}

fn lake() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("ATTACH ':memory:' AS lake; CREATE SCHEMA lake.s; CREATE SCHEMA lake.out;")
        .unwrap();
    for ddl in create_metric_tables(
        "lake",
        ("out", "t_profile_metrics"),
        ("out", "t_drift_metrics"),
    ) {
        conn.execute_batch(&ddl).unwrap();
    }
    conn
}

fn checked(def: Value, columns: &[TableColumn]) -> Checked {
    let def: MonitorDefinition = serde_json::from_value(def).unwrap();
    validate(&def, columns).unwrap()
}

fn plan<'a>(
    checked: &'a Checked,
    baseline: Option<Baseline>,
    now: NaiveDateTime,
) -> RefreshPlan<'a> {
    RefreshPlan {
        alias: "lake",
        table: ("s", "t"),
        profile_table: ("out", "t_profile_metrics"),
        drift_table: ("out", "t_drift_metrics"),
        baseline,
        checked,
        refreshed_at: now,
    }
}

/// Rows each statement changed.
fn refresh(conn: &Connection, plan: &RefreshPlan<'_>) -> Vec<usize> {
    plan.statements()
        .iter()
        .map(|sql| {
            conn.execute(sql, [])
                .unwrap_or_else(|e| panic!("{e}\n{sql}"))
        })
        .collect()
}

fn one<T: duckdb::types::FromSql>(conn: &Connection, sql: &str) -> T {
    conn.query_row(sql, [], |r| r.get(0))
        .unwrap_or_else(|e| panic!("{e}\n{sql}"))
}

fn close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() < EPS,
        "{what}: {actual} != {expected}"
    );
}

fn profile(conn: &Connection, filter: &str, col: &str) -> f64 {
    one(
        conn,
        &format!("SELECT CAST(\"{col}\" AS DOUBLE) FROM lake.out.t_profile_metrics WHERE {filter}"),
    )
}

fn drift(conn: &Connection, filter: &str, col: &str) -> f64 {
    one(
        conn,
        &format!("SELECT CAST(\"{col}\" AS DOUBLE) FROM lake.out.t_drift_metrics WHERE {filter}"),
    )
}

fn series_columns() -> Vec<TableColumn> {
    vec![
        TableColumn::new("ts", "timestamp"),
        TableColumn::new("amount", "double"),
        TableColumn::new("color", "string"),
    ]
}

/// Day 1: amounts 1..10 (red x5, blue x5) and one all-null row; day 2:
/// amounts 11..20 (red x8, blue x2). The baseline is day 1 without nulls.
fn series_fixture(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE lake.s.t (ts TIMESTAMP, amount DOUBLE, color VARCHAR);
         INSERT INTO lake.s.t SELECT TIMESTAMP '2026-01-01 01:00:00', i, CASE WHEN i <= 5 THEN 'red' ELSE 'blue' END FROM range(1, 11) r(i);
         INSERT INTO lake.s.t VALUES (TIMESTAMP '2026-01-01 12:00:00', NULL, NULL);
         INSERT INTO lake.s.t SELECT TIMESTAMP '2026-01-02 03:00:00', i + 10, CASE WHEN i <= 8 THEN 'red' ELSE 'blue' END FROM range(1, 11) r(i);
         CREATE TABLE lake.s.base AS SELECT CAST(i AS DOUBLE) AS amount, CASE WHEN i <= 5 THEN 'red' ELSE 'blue' END AS color FROM range(1, 11) r(i);",
    )
    .unwrap();
}

fn series_definition() -> Value {
    json!({
        "time_series": {"timestamp_col": "ts", "granularities": ["1 day"]},
        "slicing_exprs": ["color"],
        "baseline_table_name": "c.s.base",
        "custom_metrics": [{"name": "twice_max", "definition": "max(amount) * 2"}]
    })
}

fn baseline() -> Option<Baseline> {
    Some(Baseline {
        schema: "s".into(),
        table: "base".into(),
        columns: vec![
            ("amount".into(), ColumnKind::Numeric),
            ("color".into(), ColumnKind::Categorical),
        ],
    })
}

const DAY1: &str = "window_start = TIMESTAMP '2026-01-01 00:00:00'";
const DAY2: &str = "window_start = TIMESTAMP '2026-01-02 00:00:00'";
const WHOLE: &str = "slice_key = '' AND slice_value = ''";

fn psi(p: &[f64], q: &[f64]) -> f64 {
    p.iter()
        .zip(q)
        .map(|(p, q)| (p - q) * ((p + 1e-4) / (q + 1e-4)).ln())
        .sum()
}

fn js_distance(p: &[f64], q: &[f64]) -> f64 {
    let term = |a: f64, m: f64| if a > 0.0 { a * (a / m).ln() } else { 0.0 };
    let d: f64 = p
        .iter()
        .zip(q)
        .map(|(p, q)| {
            let m = (p + q) / 2.0;
            term(*p, m) + term(*q, m)
        })
        .sum();
    (d / (2.0 * 2f64.ln())).sqrt()
}

// covers("AC-AI17-23")
#[test]
fn profile_metrics_match_a_hand_computation() {
    let conn = lake();
    series_fixture(&conn);
    let c = checked(series_definition(), &series_columns());
    refresh(&conn, &plan(&c, baseline(), at(3, 0)));
    let amount = format!("{DAY1} AND {WHOLE} AND column_name = 'amount' AND granularity = '1 day'");
    for (col, expected) in [
        ("count", 11.0),
        ("null_count", 1.0),
        ("null_fraction", 1.0 / 11.0),
        ("distinct_count", 10.0),
        ("min", 1.0),
        ("max", 10.0),
        ("mean", 5.5),
        ("stddev", (55.0f64 / 6.0).sqrt()),
        ("p05", 1.45),
        ("p25", 3.25),
        ("p50", 5.5),
        ("p75", 7.75),
        ("p95", 9.55),
    ] {
        close(profile(&conn, &amount, col), expected, col);
    }
    let top: String = one(
        &conn,
        &format!(
            "SELECT top_values FROM lake.out.t_profile_metrics WHERE {DAY1} AND {WHOLE} AND column_name = 'color'"
        ),
    );
    assert_eq!(
        top,
        r#"[{"value":"blue","count":5},{"value":"red","count":5}]"#
    );
    close(
        profile(
            &conn,
            &format!("{DAY1} AND {WHOLE} AND column_name = ':table'"),
            "count",
        ),
        11.0,
        "rows",
    );
    let custom =
        format!("{DAY1} AND {WHOLE} AND column_name = ':custom' AND metric_name = 'twice_max'");
    close(profile(&conn, &custom, "value"), 20.0, "custom metric");
    let red = format!(
        "{DAY1} AND slice_key = 'color' AND slice_value = 'red' AND column_name = ':table'"
    );
    close(profile(&conn, &red, "count"), 5.0, "red slice");
    let null_slice = format!(
        "{DAY1} AND slice_key = 'color' AND slice_value = ':null' AND column_name = ':table'"
    );
    close(profile(&conn, &null_slice, "count"), 1.0, "null slice");
    let end: String = one(
        &conn,
        &format!(
            "SELECT CAST(window_end AS VARCHAR) FROM lake.out.t_profile_metrics WHERE {DAY1} AND column_name = ':table' AND {WHOLE}"
        ),
    );
    assert_eq!(end, "2026-01-02 00:00:00");
}

// covers("AC-AI17-23")
#[test]
fn drift_metrics_match_a_hand_computation() {
    let conn = lake();
    series_fixture(&conn);
    let c = checked(series_definition(), &series_columns());
    refresh(&conn, &plan(&c, baseline(), at(3, 0)));
    let num = |day: &str, kind: &str| {
        format!("{day} AND {WHOLE} AND column_name = 'amount' AND drift_type = '{kind}'")
    };
    // Day 2 against day 1: every value above the reference's top decile.
    let mut p = [0.0; 10];
    p[9] = 1.0;
    let q = [0.1; 10];
    let d2 = num(DAY2, "consecutive");
    for (col, expected) in [
        ("count", 10.0),
        ("reference_count", 11.0),
        ("ks", 0.9),
        ("wasserstein", 10.0),
        ("mean_delta", 10.0),
        ("null_fraction_delta", -1.0 / 11.0),
        ("psi", psi(&p, &q)),
    ] {
        close(drift(&conn, &d2, col), expected, col);
    }
    let reference: String = one(
        &conn,
        &format!(
            "SELECT CAST(reference_window_start AS VARCHAR) FROM lake.out.t_drift_metrics WHERE {d2}"
        ),
    );
    assert_eq!(reference, "2026-01-01 00:00:00");
    // Day 1 against the baseline (the same values): no drift.
    let d1 = num(DAY1, "baseline");
    for col in ["ks", "wasserstein", "psi", "mean_delta"] {
        close(drift(&conn, &d1, col), 0.0, col);
    }
    close(
        drift(&conn, &num(DAY2, "baseline"), "ks"),
        0.9,
        "baseline ks",
    );
    let none: i64 = one(
        &conn,
        &format!(
            "SELECT count(*) FROM lake.out.t_drift_metrics WHERE {}",
            num(DAY1, "consecutive")
        ),
    );
    assert_eq!(none, 0, "the first window has no previous one");
}

// covers("AC-AI17-23")
#[test]
fn categorical_drift_matches_a_hand_computation() {
    let conn = lake();
    series_fixture(&conn);
    let c = checked(series_definition(), &series_columns());
    refresh(&conn, &plan(&c, baseline(), at(3, 0)));
    // Colours: red 0.8 / blue 0.2 against 0.5 / 0.5.
    let cat =
        format!("{DAY2} AND {WHOLE} AND column_name = 'color' AND drift_type = 'consecutive'");
    let (cur, refr) = ([0.8, 0.2], [0.5, 0.5]);
    close(drift(&conn, &cat, "psi"), psi(&cur, &refr), "psi");
    close(
        drift(&conn, &cat, "js_distance"),
        js_distance(&cur, &refr),
        "js",
    );
    close(drift(&conn, &cat, "chi_squared"), 3.6, "chi2");
    close(
        drift(&conn, &cat, "reference_count"),
        11.0,
        "reference rows",
    );
}

// covers("AC-AI17-23")
#[test]
fn refreshes_are_idempotent_and_incremental_by_window() {
    let conn = lake();
    series_fixture(&conn);
    let c = checked(series_definition(), &series_columns());
    let first = refresh(&conn, &plan(&c, baseline(), at(3, 0)));
    assert!(first.iter().all(|n| *n > 0), "{first:?}");
    let again = refresh(&conn, &plan(&c, baseline(), at(3, 1)));
    assert_eq!(again, [0, 0], "a repeated refresh writes nothing");
    // A late row in day 1 (already behind the latest window) and a new day.
    conn.execute_batch(
        "INSERT INTO lake.s.t VALUES (TIMESTAMP '2026-01-01 05:00:00', 100, 'red'), (TIMESTAMP '2026-01-03 05:00:00', 5, 'red');",
    )
    .unwrap();
    let later = refresh(&conn, &plan(&c, baseline(), at(4, 0)));
    assert!(later.iter().all(|n| *n > 0), "{later:?}");
    let rows = format!("{WHOLE} AND column_name = ':table'");
    close(
        profile(&conn, &format!("{DAY1} AND {rows}"), "count"),
        11.0,
        "day 1 kept",
    );
    close(
        profile(&conn, &format!("{DAY2} AND {rows}"), "count"),
        10.0,
        "day 2 recomputed",
    );
    let day3 = "window_start = TIMESTAMP '2026-01-03 00:00:00'";
    close(
        profile(&conn, &format!("{day3} AND {rows}"), "count"),
        1.0,
        "day 3 added",
    );
    let d3 =
        format!("{day3} AND {WHOLE} AND column_name = 'amount' AND drift_type = 'consecutive'");
    close(
        drift(&conn, &d3, "mean_delta"),
        5.0 - 15.5,
        "day 3 against day 2",
    );
}

fn inference_columns(prediction: &str) -> Vec<TableColumn> {
    vec![
        TableColumn::new("ts", "timestamptz"),
        TableColumn::new("model", "string"),
        TableColumn::new("pred", prediction),
        TableColumn::new("label", prediction),
        TableColumn::new("latency", "long"),
        TableColumn::new("tin", "long"),
        TableColumn::new("tout", "long"),
    ]
}

fn model_value(conn: &Connection, metric: &str) -> f64 {
    let filter =
        format!("{DAY1} AND {WHOLE} AND column_name = ':model' AND metric_name = '{metric}'");
    profile(conn, &filter, "value")
}

// covers("AC-AI17-23")
#[test]
fn classification_quality_latency_and_tokens() {
    let conn = lake();
    conn.execute_batch(
        "CREATE TABLE lake.s.t (ts TIMESTAMPTZ, model VARCHAR, pred VARCHAR, label VARCHAR, latency BIGINT, tin BIGINT, tout BIGINT);
         INSERT INTO lake.s.t VALUES
           (TIMESTAMPTZ '2026-01-01 01:00:00+00', 'm1', 'a', 'a', 10, 1, 1),
           (TIMESTAMPTZ '2026-01-01 02:00:00+00', 'm1', 'a', 'b', 20, 2, 2),
           (TIMESTAMPTZ '2026-01-01 03:00:00+00', 'm1', 'b', 'b', 30, 3, 3),
           (TIMESTAMPTZ '2026-01-01 04:00:00+00', 'm1', 'b', 'b', 40, 4, 4),
           (TIMESTAMPTZ '2026-01-01 05:00:00+00', 'm1', 'b', NULL, 50, NULL, NULL);",
    )
    .unwrap();
    let c = checked(
        json!({"inference_log": {"timestamp_col": "ts", "granularities": ["1 day"], "model_id_col": "model",
            "prediction_col": "pred", "label_col": "label", "problem_type": "classification",
            "latency_col": "latency", "token_cols": ["tin", "tout"]}}),
        &inference_columns("string"),
    );
    refresh(&conn, &plan(&c, None, at(3, 0)));
    close(model_value(&conn, "accuracy"), 0.75, "accuracy");
    close(model_value(&conn, "precision"), 0.75, "precision");
    close(
        model_value(&conn, "recall"),
        (1.0 + 2.0 / 3.0) / 2.0,
        "recall",
    );
    close(model_value(&conn, "latency_mean"), 30.0, "latency");
    close(model_value(&conn, "tokens_mean"), 5.0, "tokens");
    let by_model =
        format!("{DAY1} AND slice_key = 'model' AND slice_value = 'm1' AND column_name = ':table'");
    close(profile(&conn, &by_model, "count"), 5.0, "model slice");
}

// covers("AC-AI17-23")
#[test]
fn regression_quality() {
    let conn = lake();
    conn.execute_batch(
        "CREATE TABLE lake.s.t (ts TIMESTAMPTZ, model VARCHAR, pred DOUBLE, label DOUBLE, latency BIGINT, tin BIGINT, tout BIGINT);
         INSERT INTO lake.s.t VALUES
           (TIMESTAMPTZ '2026-01-01 01:00:00+00', 'm1', 1, 2, 1, 1, 1),
           (TIMESTAMPTZ '2026-01-01 02:00:00+00', 'm1', 2, 2, 1, 1, 1),
           (TIMESTAMPTZ '2026-01-01 03:00:00+00', 'm1', 3, 5, 1, 1, 1);",
    )
    .unwrap();
    let c = checked(
        json!({"inference_log": {"timestamp_col": "ts", "granularities": ["1 day"], "model_id_col": "model",
            "prediction_col": "pred", "label_col": "label", "problem_type": "regression"}}),
        &inference_columns("double"),
    );
    refresh(&conn, &plan(&c, None, at(3, 0)));
    close(model_value(&conn, "mae"), 1.0, "mae");
    close(model_value(&conn, "rmse"), (5.0f64 / 3.0).sqrt(), "rmse");
}

// covers("AC-AI17-23")
#[test]
fn snapshots_compare_with_the_previous_snapshot() {
    let conn = lake();
    conn.execute_batch(
        "CREATE TABLE lake.s.t (ts TIMESTAMP, amount DOUBLE, color VARCHAR);
         INSERT INTO lake.s.t SELECT NULL, i, 'red' FROM range(1, 5) r(i);",
    )
    .unwrap();
    let c = checked(json!({"snapshot": {}}), &series_columns());
    let first = refresh(&conn, &plan(&c, None, at(5, 0)));
    assert_eq!(
        first.len(),
        2,
        "a snapshot always compares with the previous one"
    );
    conn.execute_batch("UPDATE lake.s.t SET amount = amount + 1")
        .unwrap();
    refresh(&conn, &plan(&c, None, at(6, 0)));
    let filter = "window_start = TIMESTAMP '2026-01-06 00:00:00' AND slice_key = '' AND column_name = 'amount' AND granularity = 'snapshot'";
    close(
        drift(&conn, filter, "mean_delta"),
        1.0,
        "snapshot mean delta",
    );
    close(
        drift(&conn, filter, "reference_count"),
        4.0,
        "previous snapshot rows",
    );
    close(
        profile(&conn, &format!("{filter} AND metric_name = ''"), "mean"),
        3.5,
        "snapshot mean",
    );
}
