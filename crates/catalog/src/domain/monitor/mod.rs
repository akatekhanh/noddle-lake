//! Quality monitors (business-spec quality_monitors, phase 17): a profile
//! and drift monitor kept as a property of one table. This module holds
//! the definition (openapi QualityMonitorDefinition), its validation
//! against the table's current columns, the metric tables' layout and the
//! refresh SQL a DuckDB worker runs (`sql`). Everything here is M1: the
//! definition and the table's schema in, SQL text out; no row value is
//! ever seen.

mod columns;
mod exprs;
pub mod sql;
mod tables;
#[cfg(test)]
mod tests;
mod validate;

use serde::{Deserialize, Serialize};

pub use columns::{ColumnKind, TableColumn, TimeKind, table_columns};
pub use tables::{
    DRIFT_COLUMNS, DRIFT_SUFFIX, PROFILE_COLUMNS, PROFILE_SUFFIX, iceberg_schema,
    metric_table_names,
};
pub use validate::{Checked, InferenceColumns, Windowing, validate};

/// The window lengths a time series or inference log monitor may use.
pub const GRANULARITIES: [&str; 3] = ["1 hour", "1 day", "1 week"];
/// `granularity` of a snapshot monitor's metric rows.
pub const SNAPSHOT_GRANULARITY: &str = "snapshot";
/// Most slicing expressions, profiled columns, custom metrics and alerts.
pub const MAX_SLICES: usize = 10;
pub const MAX_COLUMNS: usize = 200;
pub const MAX_CUSTOM_METRICS: usize = 20;
pub const MAX_ALERTS: usize = 50;
pub const MAX_TOKEN_COLUMNS: usize = 4;
/// Longest slicing expression and custom metric definition, in characters.
pub const MAX_SLICE_CHARS: usize = 1024;
pub const MAX_METRIC_CHARS: usize = 4096;
/// Metrics an alert may name besides custom metrics.
pub const ALERT_METRICS: [&str; 9] = [
    "psi",
    "js_distance",
    "chi_squared",
    "wasserstein",
    "ks",
    "mean_delta",
    "null_fraction_delta",
    "null_fraction",
    "count",
];

/// Profile the whole table at each refresh (no options).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {}

/// Rows bucketed into windows by a date or timestamp column.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeSeries {
    pub timestamp_col: String,
    pub granularities: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemType {
    #[default]
    Classification,
    Regression,
}

/// A model's requests: time series windows plus model quality per model id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InferenceLog {
    pub timestamp_col: String,
    pub granularities: Vec<String>,
    pub model_id_col: String,
    pub prediction_col: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_col: Option<String>,
    pub problem_type: ProblemType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_col: Option<String>,
    #[serde(default)]
    pub token_cols: Vec<String>,
}

/// One aggregate SQL expression over the table's columns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomMetric {
    pub name: String,
    pub definition: String,
}

fn utc() -> String {
    "UTC".into()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorSchedule {
    pub cron: String,
    #[serde(default = "utc")]
    pub timezone: String,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    #[default]
    Gt,
    Lt,
}

/// A threshold the console flags metric windows against.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alert {
    pub metric: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    pub comparison: Comparison,
    pub threshold: f64,
}

/// openapi QualityMonitorDefinition (M1). Exactly one of the three modes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorDefinition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_series: Option<TimeSeries>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_log: Option<InferenceLog>,
    #[serde(default)]
    pub slicing_exprs: Vec<String>,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_table_name: Option<String>,
    #[serde(default)]
    pub custom_metrics: Vec<CustomMetric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<MonitorSchedule>,
    #[serde(default)]
    pub alerts: Vec<Alert>,
}

/// One problem of a definition, at its field path (`slicing_exprs[1]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl Problem {
    pub(crate) fn at(path: impl Into<String>, message: impl Into<String>) -> Self {
        Problem {
            path: path.into(),
            message: message.into(),
        }
    }

    /// `INVALID_PARAMETER_VALUE: <path>: <message>`.
    pub fn to_error_message(&self) -> String {
        if self.path.is_empty() {
            format!("INVALID_PARAMETER_VALUE: {}", self.message)
        } else {
            format!("INVALID_PARAMETER_VALUE: {}: {}", self.path, self.message)
        }
    }
}
