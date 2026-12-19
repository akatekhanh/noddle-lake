//! A refresh's SQL: two MERGE statements a DuckDB worker runs as the
//! monitor's owner, one into each metric table, over the table attached
//! as `alias` (one catalog: the table, its baseline and the metric tables
//! are in it). Pure SQL, rendered from a checked definition (`Checked`) and
//! the tables' names; no row value is ever part of it.
//!
//! Windows: rows are bucketed per granularity with time_bucket on the
//! timestamp column (a snapshot is one window at the refresh time), then
//! repeated once per slice (the whole table is slice ('', '')). Only the
//! latest window already written and later ones are recomputed (the drift
//! statement also reads the window before, its reference). Rows are merged
//! by the table's key and updated only when a value differs, so a repeated
//! refresh writes nothing.
//!
//! Injection: identifiers are double-quoted with quotes doubled, strings
//! single-quoted with quotes doubled, and slicing expressions and custom
//! metrics are the re-rendered parses of `validate`.

mod drift;
mod profile;

use chrono::NaiveDateTime;

use super::SNAPSHOT_GRANULARITY;
use super::columns::{ColumnKind, TimeKind};
use super::tables::{DRIFT_COLUMNS, DRIFT_KEY, PROFILE_COLUMNS, PROFILE_KEY, duck_type};
use super::validate::{Checked, Windowing};

/// The baseline table and the profiled columns it has with the same kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baseline {
    pub schema: String,
    pub table: String,
    pub columns: Vec<(String, ColumnKind)>,
}

/// Everything one refresh renders.
#[derive(Clone, Debug)]
pub struct RefreshPlan<'a> {
    /// The alias the job's catalog is attached as.
    pub alias: &'a str,
    /// (schema, table) of the monitored table, the metric tables.
    pub table: (&'a str, &'a str),
    pub profile_table: (&'a str, &'a str),
    pub drift_table: (&'a str, &'a str),
    pub baseline: Option<Baseline>,
    pub checked: &'a Checked,
    /// The refresh's time: a snapshot's window, every row's refreshed_at.
    pub refreshed_at: NaiveDateTime,
}

impl RefreshPlan<'_> {
    /// The profile MERGE, then the drift MERGE when there is anything to
    /// compare (a numeric or categorical column with a previous window, a
    /// previous snapshot or a baseline).
    pub fn statements(&self) -> Vec<String> {
        let mut out = vec![profile::statement(self)];
        out.extend(drift::statement(self));
        out
    }

    fn qualified(&self, (schema, table): (&str, &str)) -> String {
        format!("{}.{}.{}", ident(self.alias), ident(schema), ident(table))
    }

    /// The baseline table, qualified (callers check there is one).
    fn qualified_baseline(&self) -> String {
        self.baseline
            .as_ref()
            .map(|b| self.qualified((&b.schema, &b.table)))
            .unwrap_or_default()
    }

    fn now(&self) -> String {
        timestamp(self.refreshed_at)
    }

    fn columns_of(&self, kind: ColumnKind) -> Vec<&str> {
        self.checked
            .columns
            .iter()
            .filter(|(_, k)| *k == kind)
            .map(|(n, _)| n.as_str())
            .collect()
    }

    fn is_snapshot(&self) -> bool {
        self.checked.windowing == Windowing::Snapshot
    }

    /// `fr`: each granularity's lower bound - the latest window_start
    /// `written_to` holds for it (the epoch when none).
    fn bounds_cte(&self, written_to: (&str, &str)) -> String {
        let table = self.qualified(written_to);
        let branches: Vec<String> = match &self.checked.windowing {
            Windowing::Snapshot => vec![format!(
                "SELECT {} AS __qm_g, {EPOCH} AS __qm_from",
                literal(SNAPSHOT_GRANULARITY)
            )],
            Windowing::Time { granularities, .. } => granularities
                .iter()
                .map(|g| {
                    format!(
                        "SELECT {g} AS __qm_g, (SELECT coalesce(max(window_start), {EPOCH}) \
                         FROM {table} WHERE granularity = {g}) AS __qm_from",
                        g = literal(g)
                    )
                })
                .collect(),
        };
        format!("fr AS ({})", branches.join(" UNION ALL "))
    }

    /// `w`: the table's rows with their granularity and window; with
    /// `lookback`, from one window before each bound.
    fn windows_cte(&self, lookback: bool) -> String {
        let source = self.qualified(self.table);
        let Windowing::Time {
            column,
            kind,
            granularities,
        } = &self.checked.windowing
        else {
            let now = self.now();
            return format!(
                "w AS (SELECT {} AS __qm_g, {now} AS __qm_ws, {now} AS __qm_we, t.* FROM {source} AS t)",
                literal(SNAPSHOT_GRANULARITY)
            );
        };
        let at = time_expr(&format!("t.{}", ident(column)), *kind);
        let branches: Vec<String> = granularities
            .iter()
            .map(|g| {
                let step = interval(g);
                let bucket = format!("time_bucket({step}, s.__qm_t)");
                let from = if lookback {
                    format!("fr.__qm_from - {step}")
                } else {
                    "fr.__qm_from".into()
                };
                format!(
                    "SELECT {gl} AS __qm_g, {bucket} AS __qm_ws, {bucket} + {step} AS __qm_we, s.* \
                     FROM (SELECT {at} AS __qm_t, t.* FROM {source} AS t) AS s, fr \
                     WHERE fr.__qm_g = {gl} AND s.__qm_t >= {from}",
                    gl = literal(g)
                )
            })
            .collect();
        format!("w AS ({})", branches.join(" UNION ALL "))
    }

    /// `sl`: every windowed row once per slice: the whole table, each
    /// slicing expression, and an inference log's model id.
    fn slices_cte(&self) -> String {
        let mut branches = vec!["SELECT '' AS __qm_sk, '' AS __qm_sv, w.* FROM w".to_string()];
        let mut slices: Vec<(String, String)> = self.checked.slices.clone();
        if let Some(inf) = &self.checked.inference {
            slices.push((inf.model_id.clone(), ident(&inf.model_id)));
        }
        for (key, expr) in &slices {
            branches.push(format!(
                "SELECT {}, coalesce(CAST(({expr}) AS VARCHAR), ':null'), w.* FROM w",
                literal(key)
            ));
        }
        format!("sl AS MATERIALIZED ({})", branches.join(" UNION ALL "))
    }
}

/// The key columns of a windowed, sliced row.
const KEYS: &str = "__qm_g, __qm_ws, __qm_we, __qm_sk, __qm_sv";
const EPOCH: &str = "TIMESTAMP '1970-01-01 00:00:00'";

/// A double-quoted identifier.
pub fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// A single-quoted string literal.
pub fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn timestamp(t: NaiveDateTime) -> String {
    format!("TIMESTAMP '{}'", t.format("%Y-%m-%d %H:%M:%S%.6f"))
}

fn interval(granularity: &str) -> String {
    format!("INTERVAL {}", literal(granularity))
}

/// A UTC TIMESTAMP of a date or timestamp column (timestamptz values keep
/// their instant whatever the session's time zone).
fn time_expr(column: &str, kind: TimeKind) -> String {
    match kind {
        TimeKind::Date => format!("CAST({column} AS TIMESTAMP)"),
        TimeKind::Timestamp => format!("make_timestamp(epoch_us({column}))"),
    }
}

/// `a.k = b.k AND ...` over `keys`.
fn same(a: &str, b: &str, keys: &[&str]) -> String {
    keys.iter()
        .map(|k| format!("{a}.{k} = {b}.{k}"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// The row source cast to a metric table's columns, in its order; the
/// rows carry the windowed keys as __qm_* and the rest under their names.
fn cast_source(rows: &str, columns: &[(&str, &str, bool)], now: &str) -> String {
    let select: Vec<String> = columns
        .iter()
        .map(|(name, ty, _)| {
            let from = match *name {
                "window_start" => "r.__qm_ws".to_string(),
                "window_end" => "r.__qm_we".to_string(),
                "granularity" => "r.__qm_g".to_string(),
                "slice_key" => "r.__qm_sk".to_string(),
                "slice_value" => "r.__qm_sv".to_string(),
                "refreshed_at" => now.to_string(),
                other => format!("r.{}", ident(other)),
            };
            format!("CAST({from} AS {}) AS {}", duck_type(ty), ident(name))
        })
        .collect();
    format!("SELECT {} FROM ({rows}) AS r", select.join(", "))
}

/// MERGE `source` (columns named as the table's) into `target` on `key`;
/// a matched row is updated only when a value other than refreshed_at
/// differs.
fn merge(target: &str, source: &str, columns: &[(&str, &str, bool)], key: &[&str]) -> String {
    let names: Vec<String> = columns.iter().map(|(n, _, _)| ident(n)).collect();
    let on: Vec<String> = key
        .iter()
        .map(|k| format!("target.{0} = src.{0}", ident(k)))
        .collect();
    let rest: Vec<&str> = columns
        .iter()
        .map(|(n, _, _)| *n)
        .filter(|n| !key.contains(n))
        .collect();
    let changed: Vec<String> = rest
        .iter()
        .filter(|n| **n != "refreshed_at")
        .map(|n| format!("target.{0} IS DISTINCT FROM src.{0}", ident(n)))
        .collect();
    let set: Vec<String> = rest
        .iter()
        .map(|n| format!("{0} = src.{0}", ident(n)))
        .collect();
    let values: Vec<String> = names.iter().map(|n| format!("src.{n}")).collect();
    format!(
        "MERGE INTO {target} AS target USING ({source}) AS src ON {} \
         WHEN MATCHED AND ({}) THEN UPDATE SET {} \
         WHEN NOT MATCHED THEN INSERT ({}) VALUES ({})",
        on.join(" AND "),
        changed.join(" OR "),
        set.join(", "),
        names.join(", "),
        values.join(", ")
    )
}

/// `CREATE TABLE IF NOT EXISTS` of a metric table (tests and tools; the
/// control plane creates them through the catalog).
pub fn create_table(qualified: &str, columns: &[(&str, &str, bool)]) -> String {
    let cols: Vec<String> = columns
        .iter()
        .map(|(n, ty, required)| {
            let null = if *required { " NOT NULL" } else { "" };
            format!("{} {}{null}", ident(n), duck_type(ty))
        })
        .collect();
    format!(
        "CREATE TABLE IF NOT EXISTS {qualified} ({})",
        cols.join(", ")
    )
}

/// The profile and drift tables' DDL under `alias`.
pub fn create_metric_tables(
    alias: &str,
    profile: (&str, &str),
    drift: (&str, &str),
) -> [String; 2] {
    let q = |(s, t): (&str, &str)| format!("{}.{}.{}", ident(alias), ident(s), ident(t));
    [
        create_table(&q(profile), PROFILE_COLUMNS),
        create_table(&q(drift), DRIFT_COLUMNS),
    ]
}

pub(crate) fn profile_merge(plan: &RefreshPlan<'_>, rows_with_ctes: &str) -> String {
    let source = cast_source(rows_with_ctes, PROFILE_COLUMNS, &plan.now());
    merge(
        &plan.qualified(plan.profile_table),
        &source,
        PROFILE_COLUMNS,
        &PROFILE_KEY,
    )
}

pub(crate) fn drift_merge(plan: &RefreshPlan<'_>, rows_with_ctes: &str) -> String {
    let source = cast_source(rows_with_ctes, DRIFT_COLUMNS, &plan.now());
    merge(
        &plan.qualified(plan.drift_table),
        &source,
        DRIFT_COLUMNS,
        &DRIFT_KEY,
    )
}
