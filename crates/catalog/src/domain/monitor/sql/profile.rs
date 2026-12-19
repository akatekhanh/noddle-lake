//! The profile statement: per granularity, window, slice and column the
//! counts, nulls, distinct values, moments, percentiles and top values,
//! plus the table row, custom metrics and an inference log's model rows.

use super::super::ProblemType;
use super::super::columns::ColumnKind;
use super::super::validate::InferenceColumns;
use super::{KEYS, RefreshPlan, ident, literal, profile_merge};

/// Columns a profile row carries besides its key, in order.
const STATS: [&str; 15] = [
    "count",
    "null_count",
    "null_fraction",
    "distinct_count",
    "min",
    "max",
    "mean",
    "stddev",
    "p05",
    "p25",
    "p50",
    "p75",
    "p95",
    "top_values",
    "value",
];

const PERCENTILES: [(&str, &str); 5] = [
    ("p05", "0.05"),
    ("p25", "0.25"),
    ("p50", "0.5"),
    ("p75", "0.75"),
    ("p95", "0.95"),
];

/// Most frequent values kept per categorical column and window.
const TOP_VALUES: u32 = 10;

/// One profile row per group of `from`: the key, its column, metric and
/// type, the `given` statistics and NULL for the others.
fn row(names: (&str, &str, &str), given: &[(&str, String)], from: &str) -> String {
    let (column, metric, data_type) = names;
    let stats: Vec<String> = STATS
        .iter()
        .map(|s| {
            let value = given
                .iter()
                .find(|(n, _)| n == s)
                .map_or("NULL", |(_, v)| v.as_str());
            format!("{value} AS {}", ident(s))
        })
        .collect();
    format!(
        "SELECT {KEYS}, {} AS column_name, {} AS metric_name, {} AS data_type, {} FROM {from} GROUP BY {KEYS}",
        literal(column),
        literal(metric),
        literal(data_type),
        stats.join(", ")
    )
}

fn counts(x: &str) -> Vec<(&'static str, String)> {
    vec![
        ("count", "count(*)".into()),
        ("null_count", format!("count(*) - count({x})")),
        (
            "null_fraction",
            format!("CAST(count(*) - count({x}) AS DOUBLE) / count(*)"),
        ),
        ("distinct_count", format!("count(DISTINCT {x})")),
    ]
}

fn numeric(column: &str) -> String {
    let mut given = counts("__qm_x");
    given.extend([
        ("min", "min(__qm_x)".to_string()),
        ("max", "max(__qm_x)".into()),
        ("mean", "avg(__qm_x)".into()),
        ("stddev", "stddev_samp(__qm_x)".into()),
    ]);
    given.extend(
        PERCENTILES
            .iter()
            .map(|(n, p)| (*n, format!("quantile_cont(__qm_x, {p})"))),
    );
    let from = format!(
        "(SELECT {KEYS}, CAST({} AS DOUBLE) AS __qm_x FROM sl) AS a",
        ident(column)
    );
    row((column, "", "numeric"), &given, &from)
}

/// A JSON string of a VARCHAR (quotes, backslashes and the common control
/// characters escaped; the console parses it defensively).
fn json_string(v: &str) -> String {
    let mut e = format!("replace({v}, '\\', '\\\\')");
    for (from, to) in [
        ("'\"'", "'\\\"'"),
        ("chr(10)", "'\\n'"),
        ("chr(13)", "'\\r'"),
        ("chr(9)", "'\\t'"),
    ] {
        e = format!("replace({e}, {from}, {to})");
    }
    format!("'\"' || {e} || '\"'")
}

/// `top_<i>`: the most frequent values of a categorical column per group,
/// as JSON text `[{"value":..,"count":..},..]`.
fn top_cte(i: usize, column: &str) -> String {
    format!(
        "top_{i} AS (SELECT {KEYS}, '[' || string_agg('{{\"value\":' || {json} || ',\"count\":' || CAST(__qm_n AS VARCHAR) || '}}', ',' \
         ORDER BY __qm_n DESC, __qm_v) || ']' AS __qm_top FROM (SELECT {KEYS}, __qm_v, count(*) AS __qm_n, \
         row_number() OVER (PARTITION BY {KEYS} ORDER BY count(*) DESC, __qm_v) AS __qm_rk \
         FROM (SELECT {KEYS}, CAST({c} AS VARCHAR) AS __qm_v FROM sl WHERE {c} IS NOT NULL) \
         GROUP BY {KEYS}, __qm_v) WHERE __qm_rk <= {TOP_VALUES} GROUP BY {KEYS})",
        json = json_string("__qm_v"),
        c = ident(column)
    )
}

fn categorical(i: usize, column: &str) -> String {
    let mut given = counts("__qm_v");
    given.push(("top_values", "any_value(__qm_top)".into()));
    let from = format!(
        "(SELECT {KEYS}, CAST({} AS VARCHAR) AS __qm_v FROM sl) AS a LEFT JOIN top_{i} USING ({KEYS})",
        ident(column)
    );
    row((column, "", "categorical"), &given, &from)
}

fn other(column: &str) -> String {
    row((column, "", "other"), &counts(&ident(column)), "sl")
}

fn custom(name: &str, expr: &str) -> String {
    let given = [("value", format!("CAST(({expr}) AS DOUBLE)"))];
    row((":custom", name, "custom"), &given, "sl")
}

fn model(metric: &str, value: String, count: &str, from: &str) -> String {
    let given = [("count", count.to_string()), ("value", value)];
    row((":model", metric, "model"), &given, from)
}

/// Model quality CTEs and rows of an inference log with labels.
fn quality(inf: &InferenceColumns, ctes: &mut Vec<String>, rows: &mut Vec<String>) {
    let Some(label) = &inf.label else {
        return;
    };
    let (p, l) = (ident(&inf.prediction), ident(label));
    let ty = match inf.problem_type {
        ProblemType::Classification => "VARCHAR",
        ProblemType::Regression => "DOUBLE",
    };
    ctes.push(format!(
        "lbl AS (SELECT {KEYS}, CAST({p} AS {ty}) AS __qm_p, CAST({l} AS {ty}) AS __qm_l \
         FROM sl WHERE {p} IS NOT NULL AND {l} IS NOT NULL)"
    ));
    if inf.problem_type == ProblemType::Regression {
        rows.push(model(
            "mae",
            "avg(abs(__qm_p - __qm_l))".into(),
            "count(*)",
            "lbl",
        ));
        rows.push(model(
            "rmse",
            "sqrt(avg((__qm_p - __qm_l) * (__qm_p - __qm_l)))".into(),
            "count(*)",
            "lbl",
        ));
        return;
    }
    ctes.push(format!(
        "cpp AS (SELECT {KEYS}, __qm_p AS __qm_k, count(*) AS __qm_pp, count(*) FILTER (WHERE __qm_p = __qm_l) AS __qm_tp FROM lbl GROUP BY {KEYS}, __qm_p), \
         cap AS (SELECT {KEYS}, __qm_l AS __qm_k, count(*) AS __qm_ap FROM lbl GROUP BY {KEYS}, __qm_l), \
         cpr AS (SELECT {KEYS}, __qm_k, coalesce(__qm_tp, 0) AS __qm_tp, coalesce(__qm_pp, 0) AS __qm_pp, coalesce(__qm_ap, 0) AS __qm_ap \
         FROM cpp FULL OUTER JOIN cap USING ({KEYS}, __qm_k))"
    ));
    rows.push(model(
        "accuracy",
        "avg(CASE WHEN __qm_p = __qm_l THEN 1.0 ELSE 0.0 END)".into(),
        "count(*)",
        "lbl",
    ));
    rows.push(model(
        "precision",
        "avg(CAST(__qm_tp AS DOUBLE) / __qm_pp) FILTER (WHERE __qm_pp > 0)".into(),
        "NULL",
        "cpr",
    ));
    rows.push(model(
        "recall",
        "avg(CAST(__qm_tp AS DOUBLE) / __qm_ap) FILTER (WHERE __qm_ap > 0)".into(),
        "NULL",
        "cpr",
    ));
}

/// Latency and token rows of an inference log.
fn usage(inf: &InferenceColumns, rows: &mut Vec<String>) {
    if let Some(lat) = &inf.latency {
        let l = ident(lat);
        rows.push(model(
            "latency_mean",
            format!("avg(CAST({l} AS DOUBLE))"),
            &format!("count({l})"),
            "sl",
        ));
    }
    if !inf.tokens.is_empty() {
        let cols: Vec<String> = inf.tokens.iter().map(|t| ident(t)).collect();
        let sum: Vec<String> = cols.iter().map(|c| format!("coalesce({c}, 0)")).collect();
        let any: Vec<String> = cols.iter().map(|c| format!("{c} IS NOT NULL")).collect();
        let filter = format!("FILTER (WHERE {})", any.join(" OR "));
        let value = format!("avg(CAST({} AS DOUBLE)) {filter}", sum.join(" + "));
        rows.push(model(
            "tokens_mean",
            value,
            &format!("count(*) {filter}"),
            "sl",
        ));
    }
}

/// The profile MERGE.
pub(super) fn statement(plan: &RefreshPlan<'_>) -> String {
    let mut ctes = vec![
        plan.bounds_cte(plan.profile_table),
        plan.windows_cte(false),
        plan.slices_cte(),
    ];
    let table = [("count", "count(*)".to_string())];
    let mut rows = vec![row((":table", "", "table"), &table, "sl")];
    for (i, (column, kind)) in plan.checked.columns.iter().enumerate() {
        rows.push(match kind {
            ColumnKind::Numeric => numeric(column),
            ColumnKind::Categorical => {
                ctes.push(top_cte(i, column));
                categorical(i, column)
            }
            ColumnKind::Other => other(column),
        });
    }
    rows.extend(plan.checked.custom.iter().map(|(n, e)| custom(n, e)));
    if let Some(inf) = &plan.checked.inference {
        quality(inf, &mut ctes, &mut rows);
        usage(inf, &mut rows);
    }
    let source = format!("WITH {} {}", ctes.join(", "), rows.join(" UNION ALL "));
    profile_merge(plan, &source)
}
