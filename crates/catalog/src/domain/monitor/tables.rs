//! The two metric tables a monitor writes: names, Iceberg schemas and
//! merge keys. The refresh SQL (`sql`) writes exactly these columns.

use serde_json::{Value, json};

/// `<table>_profile_metrics` and `<table>_drift_metrics`.
pub const PROFILE_SUFFIX: &str = "_profile_metrics";
pub const DRIFT_SUFFIX: &str = "_drift_metrics";

/// (name, Iceberg type, required). Rows are keyed by `PROFILE_KEY`.
/// Column rows have metric_name ''; the table row is column ':table',
/// custom metrics ':custom' and model metrics ':model' (metric_name names
/// them, `value` holds them). The whole-table slice is ('', '').
pub const PROFILE_COLUMNS: &[(&str, &str, bool)] = &[
    ("window_start", "timestamp", true),
    ("window_end", "timestamp", true),
    ("granularity", "string", true),
    ("slice_key", "string", true),
    ("slice_value", "string", true),
    ("column_name", "string", true),
    ("metric_name", "string", true),
    ("data_type", "string", true),
    ("count", "long", false),
    ("null_count", "long", false),
    ("null_fraction", "double", false),
    ("distinct_count", "long", false),
    ("min", "double", false),
    ("max", "double", false),
    ("mean", "double", false),
    ("stddev", "double", false),
    ("p05", "double", false),
    ("p25", "double", false),
    ("p50", "double", false),
    ("p75", "double", false),
    ("p95", "double", false),
    ("top_values", "string", false),
    ("value", "double", false),
    ("refreshed_at", "timestamp", true),
];

pub const PROFILE_KEY: [&str; 6] = [
    "window_start",
    "granularity",
    "slice_key",
    "slice_value",
    "column_name",
    "metric_name",
];

/// (name, Iceberg type, required). Rows are keyed by `DRIFT_KEY`;
/// drift_type is 'consecutive' (against the previous window) or
/// 'baseline' (against the baseline table, whole-table slice only).
pub const DRIFT_COLUMNS: &[(&str, &str, bool)] = &[
    ("window_start", "timestamp", true),
    ("window_end", "timestamp", true),
    ("granularity", "string", true),
    ("slice_key", "string", true),
    ("slice_value", "string", true),
    ("column_name", "string", true),
    ("data_type", "string", true),
    ("drift_type", "string", true),
    ("reference_window_start", "timestamp", false),
    ("count", "long", false),
    ("reference_count", "long", false),
    ("psi", "double", false),
    ("js_distance", "double", false),
    ("chi_squared", "double", false),
    ("wasserstein", "double", false),
    ("ks", "double", false),
    ("mean_delta", "double", false),
    ("null_fraction_delta", "double", false),
    ("refreshed_at", "timestamp", true),
];

pub const DRIFT_KEY: [&str; 6] = [
    "window_start",
    "granularity",
    "slice_key",
    "slice_value",
    "column_name",
    "drift_type",
];

/// The metric tables' names for monitored table `table`.
pub fn metric_table_names(table: &str) -> (String, String) {
    (
        format!("{table}{PROFILE_SUFFIX}"),
        format!("{table}{DRIFT_SUFFIX}"),
    )
}

/// The Iceberg schema (JSON) of a metric table.
pub fn iceberg_schema(columns: &[(&str, &str, bool)]) -> Value {
    let fields: Vec<Value> = columns
        .iter()
        .zip(1i64..)
        .map(|((name, ty, required), id)| {
            json!({"id": id, "name": name, "required": required, "type": ty})
        })
        .collect();
    json!({"type": "struct", "schema-id": 0, "fields": fields})
}

/// The DuckDB type of an Iceberg type of these tables.
pub(crate) fn duck_type(iceberg: &str) -> &'static str {
    match iceberg {
        "timestamp" => "TIMESTAMP",
        "long" => "BIGINT",
        "double" => "DOUBLE",
        _ => "VARCHAR",
    }
}
