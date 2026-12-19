//! A definition checked against the table's current columns: every problem
//! with the field path it is at, or what a refresh needs - the windowing,
//! the profiled columns with their kind, and the slicing expressions and
//! custom metrics re-rendered from their parse.

use std::collections::BTreeSet;

use super::columns::{ColumnKind, TableColumn, TimeKind, find};
use super::exprs::{Role, checked};
use super::{
    ALERT_METRICS, GRANULARITIES, InferenceLog, MAX_ALERTS, MAX_COLUMNS, MAX_CUSTOM_METRICS,
    MAX_METRIC_CHARS, MAX_SLICE_CHARS, MAX_SLICES, MAX_TOKEN_COLUMNS, MonitorDefinition, Problem,
    ProblemType,
};
use crate::domain::TableFullName;

/// How rows fall into windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Windowing {
    /// One window per refresh over the whole table.
    Snapshot,
    /// Buckets of a date or timestamp column, one series per granularity.
    Time {
        column: String,
        kind: TimeKind,
        granularities: Vec<String>,
    },
}

/// The model columns of an inference log monitor (schema spelling).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InferenceColumns {
    pub model_id: String,
    pub prediction: String,
    pub label: Option<String>,
    pub problem_type: ProblemType,
    pub latency: Option<String>,
    pub tokens: Vec<String>,
}

/// A valid definition, as a refresh renders it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub windowing: Windowing,
    pub inference: Option<InferenceColumns>,
    /// Profiled columns in schema order, with their kind.
    pub columns: Vec<(String, ColumnKind)>,
    /// (slice key, rendered expression): the key is the rendered text.
    pub slices: Vec<(String, String)>,
    /// (name, rendered aggregate expression).
    pub custom: Vec<(String, String)>,
    /// The baseline table's full name, as given.
    pub baseline: Option<String>,
}

type Problems = Vec<Problem>;

/// The column `name` refers to, with the kind it must have; the problem
/// goes to `path`.
fn column(
    columns: &[TableColumn],
    name: &str,
    path: &str,
    allowed: &[ColumnKind],
    problems: &mut Problems,
) -> Option<String> {
    let Some(c) = find(columns, name) else {
        problems.push(Problem::at(
            path,
            format!("{name} is not a column of the table"),
        ));
        return None;
    };
    match c.kind() {
        Some(k) if allowed.contains(&k) => Some(c.name.clone()),
        _ => {
            let kinds: Vec<&str> = allowed.iter().map(|k| k.as_str()).collect();
            problems.push(Problem::at(
                path,
                format!(
                    "{name} is {}; a {} column is needed",
                    c.iceberg_type,
                    kinds.join(" or ")
                ),
            ));
            None
        }
    }
}

fn granularities(raw: &[String], path: &str, problems: &mut Problems) -> Vec<String> {
    if raw.is_empty() {
        problems.push(Problem::at(path, "give at least one granularity"));
    }
    let mut seen = BTreeSet::new();
    for (i, g) in raw.iter().enumerate() {
        if !GRANULARITIES.contains(&g.as_str()) {
            problems.push(Problem::at(
                format!("{path}[{i}]"),
                format!("{g:?} is not one of {}", GRANULARITIES.join(", ")),
            ));
        } else if !seen.insert(g.clone()) {
            problems.push(Problem::at(
                format!("{path}[{i}]"),
                format!("{g} is repeated"),
            ));
        }
    }
    raw.to_vec()
}

fn time_column(
    columns: &[TableColumn],
    name: &str,
    path: &str,
    problems: &mut Problems,
) -> Option<(String, TimeKind)> {
    let Some(c) = find(columns, name) else {
        problems.push(Problem::at(
            path,
            format!("{name} is not a column of the table"),
        ));
        return None;
    };
    match c.time_kind() {
        Some(k) => Some((c.name.clone(), k)),
        None => {
            problems.push(Problem::at(
                path,
                format!(
                    "{name} is {}; a date or timestamp column is needed",
                    c.iceberg_type
                ),
            ));
            None
        }
    }
}

fn windowing(
    def: &MonitorDefinition,
    columns: &[TableColumn],
    problems: &mut Problems,
) -> Windowing {
    let modes = usize::from(def.snapshot.is_some())
        + usize::from(def.time_series.is_some())
        + usize::from(def.inference_log.is_some());
    if modes != 1 {
        problems.push(Problem::at(
            "",
            "give exactly one of snapshot, time_series and inference_log",
        ));
    }
    let (prefix, ts, grans) = match (&def.time_series, &def.inference_log) {
        (Some(t), _) => ("time_series", &t.timestamp_col, &t.granularities),
        (None, Some(i)) => ("inference_log", &i.timestamp_col, &i.granularities),
        (None, None) => return Windowing::Snapshot,
    };
    let granularities = granularities(grans, &format!("{prefix}.granularities"), problems);
    match time_column(columns, ts, &format!("{prefix}.timestamp_col"), problems) {
        Some((column, kind)) => Windowing::Time {
            column,
            kind,
            granularities,
        },
        None => Windowing::Snapshot,
    }
}

fn inference(
    log: &InferenceLog,
    columns: &[TableColumn],
    problems: &mut Problems,
) -> Option<InferenceColumns> {
    use ColumnKind::{Categorical, Numeric};
    let at = |f: &str| format!("inference_log.{f}");
    let outcome: &[ColumnKind] = match log.problem_type {
        ProblemType::Classification => &[Categorical, Numeric],
        ProblemType::Regression => &[Numeric],
    };
    let model_id = column(
        columns,
        &log.model_id_col,
        &at("model_id_col"),
        &[Categorical, Numeric],
        problems,
    );
    let prediction = column(
        columns,
        &log.prediction_col,
        &at("prediction_col"),
        outcome,
        problems,
    );
    let label = log
        .label_col
        .as_deref()
        .map(|l| column(columns, l, &at("label_col"), outcome, problems));
    let latency = log
        .latency_col
        .as_deref()
        .map(|l| column(columns, l, &at("latency_col"), &[Numeric], problems));
    if log.token_cols.len() > MAX_TOKEN_COLUMNS {
        problems.push(Problem::at(
            at("token_cols"),
            format!("at most {MAX_TOKEN_COLUMNS} columns"),
        ));
    }
    let tokens: Vec<Option<String>> = log
        .token_cols
        .iter()
        .enumerate()
        .map(|(i, t)| {
            column(
                columns,
                t,
                &format!("{}[{i}]", at("token_cols")),
                &[Numeric],
                problems,
            )
        })
        .collect();
    Some(InferenceColumns {
        model_id: model_id?,
        prediction: prediction?,
        label: label.flatten(),
        problem_type: log.problem_type,
        latency: latency.flatten(),
        tokens: tokens.into_iter().collect::<Option<Vec<_>>>()?,
    })
}

/// The columns to profile: the ones named, else every supported column.
fn monitored(
    def: &MonitorDefinition,
    columns: &[TableColumn],
    problems: &mut Problems,
) -> Vec<(String, ColumnKind)> {
    if def.columns.is_empty() {
        return columns
            .iter()
            .filter_map(|c| c.kind().map(|k| (c.name.clone(), k)))
            .take(MAX_COLUMNS)
            .collect();
    }
    if def.columns.len() > MAX_COLUMNS {
        problems.push(Problem::at(
            "columns",
            format!("at most {MAX_COLUMNS} columns"),
        ));
    }
    let all = [
        ColumnKind::Numeric,
        ColumnKind::Categorical,
        ColumnKind::Other,
    ];
    let mut out: Vec<(String, ColumnKind)> = Vec::new();
    for (i, name) in def.columns.iter().enumerate() {
        let path = format!("columns[{i}]");
        let Some(n) = column(columns, name, &path, &all, problems) else {
            continue;
        };
        if out.iter().any(|(o, _)| *o == n) {
            problems.push(Problem::at(path, format!("{n} is repeated")));
            continue;
        }
        let kind = find(columns, &n)
            .and_then(TableColumn::kind)
            .unwrap_or(ColumnKind::Other);
        out.push((n, kind));
    }
    out
}

fn expressions(
    raw: &[String],
    (field, max, max_chars, role): (&str, usize, usize, Role),
    columns: &[TableColumn],
    problems: &mut Problems,
) -> Vec<String> {
    if raw.len() > max {
        problems.push(Problem::at(field, format!("at most {max} entries")));
    }
    let mut out = Vec::new();
    for (i, sql) in raw.iter().enumerate() {
        let path = format!("{field}[{i}]");
        if sql.chars().count() > max_chars {
            problems.push(Problem::at(
                path,
                format!("longer than {max_chars} characters"),
            ));
            continue;
        }
        out.extend(checked(sql, &path, role, columns, problems));
    }
    out
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && name.len() <= 64
}

fn custom_metrics(
    def: &MonitorDefinition,
    columns: &[TableColumn],
    problems: &mut Problems,
) -> Vec<(String, String)> {
    let mut seen = BTreeSet::new();
    for (i, m) in def.custom_metrics.iter().enumerate() {
        let path = format!("custom_metrics[{i}].name");
        if !is_identifier(&m.name) {
            problems.push(Problem::at(
                path,
                "a name is [a-z_][a-z0-9_]*, at most 64 characters",
            ));
        } else if !seen.insert(m.name.clone()) || ALERT_METRICS.contains(&m.name.as_str()) {
            problems.push(Problem::at(
                path,
                format!("{} is already a metric name", m.name),
            ));
        }
    }
    let raw: Vec<String> = def
        .custom_metrics
        .iter()
        .map(|m| m.definition.clone())
        .collect();
    let field = (
        "custom_metrics",
        MAX_CUSTOM_METRICS,
        MAX_METRIC_CHARS,
        Role::Metric,
    );
    let rendered = expressions(&raw, field, columns, problems);
    def.custom_metrics
        .iter()
        .map(|m| m.name.clone())
        .zip(rendered)
        .collect()
}

fn alerts(def: &MonitorDefinition, profiled: &[(String, ColumnKind)], problems: &mut Problems) {
    if def.alerts.len() > MAX_ALERTS {
        problems.push(Problem::at(
            "alerts",
            format!("at most {MAX_ALERTS} alerts"),
        ));
    }
    for (i, a) in def.alerts.iter().enumerate() {
        let known = ALERT_METRICS.contains(&a.metric.as_str())
            || def.custom_metrics.iter().any(|m| m.name == a.metric);
        if !known {
            problems.push(Problem::at(
                format!("alerts[{i}].metric"),
                format!("{} is not a metric of this monitor", a.metric),
            ));
        }
        if let Some(c) = &a.column
            && !profiled.iter().any(|(p, _)| p.eq_ignore_ascii_case(c))
        {
            problems.push(Problem::at(
                format!("alerts[{i}].column"),
                format!("{c} is not a profiled column"),
            ));
        }
        if !a.threshold.is_finite() {
            problems.push(Problem::at(
                format!("alerts[{i}].threshold"),
                "a finite number is needed",
            ));
        }
    }
}

fn baseline(def: &MonitorDefinition, problems: &mut Problems) -> Option<String> {
    let raw = def
        .baseline_table_name
        .as_deref()
        .filter(|b| !b.is_empty())?;
    if TableFullName::parse(raw).is_err() {
        problems.push(Problem::at(
            "baseline_table_name",
            "a catalog.schema.table name is needed",
        ));
    }
    Some(raw.to_string())
}

/// Every problem of `def` against `columns`, or what a refresh needs.
pub fn validate(def: &MonitorDefinition, columns: &[TableColumn]) -> Result<Checked, Vec<Problem>> {
    let mut problems = Vec::new();
    let windowing = windowing(def, columns, &mut problems);
    let inference = def
        .inference_log
        .as_ref()
        .and_then(|log| inference(log, columns, &mut problems));
    let profiled = monitored(def, columns, &mut problems);
    let field = ("slicing_exprs", MAX_SLICES, MAX_SLICE_CHARS, Role::Slice);
    let slices = expressions(&def.slicing_exprs, field, columns, &mut problems);
    let custom = custom_metrics(def, columns, &mut problems);
    alerts(def, &profiled, &mut problems);
    let baseline = baseline(def, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Checked {
        windowing,
        inference,
        columns: profiled,
        slices: slices.into_iter().map(|s| (s.clone(), s)).collect(),
        custom,
        baseline,
    })
}
