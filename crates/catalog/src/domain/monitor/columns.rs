//! The monitored table's columns, read from its current Iceberg schema,
//! and how a monitor treats each type.

use serde::Serialize;
use serde_json::Value;

/// How a column is profiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKind {
    /// int, long, float, double, decimal: moments, percentiles, numeric drift.
    Numeric,
    /// string, boolean, uuid: top values, categorical drift.
    Categorical,
    /// date, time and timestamps: counts, nulls and distinct counts only.
    Other,
}

impl ColumnKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ColumnKind::Numeric => "numeric",
            ColumnKind::Categorical => "categorical",
            ColumnKind::Other => "other",
        }
    }
}

/// A column that can bucket rows into windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeKind {
    Date,
    Timestamp,
}

/// A top-level column of the table: its name and Iceberg type (a primitive
/// type name, or "nested" for struct, list and map).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumn {
    pub name: String,
    pub iceberg_type: String,
}

impl TableColumn {
    pub fn new(name: &str, iceberg_type: &str) -> Self {
        TableColumn {
            name: name.into(),
            iceberg_type: iceberg_type.into(),
        }
    }

    /// None for types a monitor does not profile (binary, fixed, nested).
    pub fn kind(&self) -> Option<ColumnKind> {
        let t = self.iceberg_type.as_str();
        match t {
            "int" | "long" | "float" | "double" => Some(ColumnKind::Numeric),
            _ if t.starts_with("decimal") => Some(ColumnKind::Numeric),
            "string" | "boolean" | "uuid" => Some(ColumnKind::Categorical),
            "date" | "time" | "timestamp" | "timestamptz" | "timestamp_ns" | "timestamptz_ns" => {
                Some(ColumnKind::Other)
            }
            _ => None,
        }
    }

    pub fn time_kind(&self) -> Option<TimeKind> {
        match self.iceberg_type.as_str() {
            "date" => Some(TimeKind::Date),
            "timestamp" | "timestamptz" | "timestamp_ns" | "timestamptz_ns" => {
                Some(TimeKind::Timestamp)
            }
            _ => None,
        }
    }
}

/// The top-level columns of the current schema in stored Iceberg table
/// metadata, in schema order.
pub fn table_columns(metadata: Option<&Value>) -> Vec<TableColumn> {
    let Some(m) = metadata else {
        return Vec::new();
    };
    let current = m.get("current-schema-id").and_then(Value::as_i64);
    let schema = m.get("schemas").and_then(Value::as_array).and_then(|all| {
        all.iter()
            .find(|s| s.get("schema-id").and_then(Value::as_i64) == current)
    });
    let fields = schema
        .and_then(|s| s.get("fields"))
        .and_then(Value::as_array);
    fields
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = f.get("name").and_then(Value::as_str)?;
            let ty = f.get("type").and_then(Value::as_str).unwrap_or("nested");
            Some(TableColumn::new(name, ty))
        })
        .collect()
}

/// The column a reference names: an exact match, else the only
/// case-insensitive one.
pub(crate) fn find<'a>(columns: &'a [TableColumn], name: &str) -> Option<&'a TableColumn> {
    if let Some(c) = columns.iter().find(|c| c.name == name) {
        return Some(c);
    }
    let mut matches = columns.iter().filter(|c| c.name.eq_ignore_ascii_case(name));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}
