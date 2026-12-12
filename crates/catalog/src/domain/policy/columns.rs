//! The columns a policy may reference: the table's current Iceberg schema,
//! with each type reduced to the classes the type check tells apart.

use std::fmt;

use serde_json::Value;

/// What the type check knows about a column or an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnType {
    Boolean,
    Number,
    Text,
    /// date, time and timestamp types.
    Temporal,
    /// Binary, nested and other types the check does not reason about.
    Other,
}

impl fmt::Display for ColumnType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ColumnType::Boolean => "boolean",
            ColumnType::Number => "number",
            ColumnType::Text => "string",
            ColumnType::Temporal => "date/time",
            ColumnType::Other => "other",
        })
    }
}

/// Iceberg primitive type name -> class.
fn column_type(iceberg_type: &Value) -> ColumnType {
    let Some(name) = iceberg_type.as_str() else {
        return ColumnType::Other;
    };
    match name {
        "boolean" => ColumnType::Boolean,
        "int" | "long" | "float" | "double" => ColumnType::Number,
        "string" | "uuid" => ColumnType::Text,
        "date" | "time" | "timestamp" | "timestamptz" | "timestamp_ns" | "timestamptz_ns" => {
            ColumnType::Temporal
        }
        other if other.starts_with("decimal") => ColumnType::Number,
        _ => ColumnType::Other,
    }
}

/// The table's top-level columns in schema order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableColumns {
    columns: Vec<(String, ColumnType)>,
}

impl TableColumns {
    pub fn new(columns: Vec<(String, ColumnType)>) -> Self {
        TableColumns { columns }
    }

    /// Columns of the current schema in stored Iceberg table metadata.
    pub fn from_iceberg_metadata(metadata: Option<&Value>) -> Self {
        let Some(m) = metadata else {
            return TableColumns::default();
        };
        let current = m.get("current-schema-id").and_then(Value::as_i64);
        let schemas = m.get("schemas").and_then(Value::as_array);
        let schema = schemas.and_then(|all| {
            all.iter()
                .find(|s| s.get("schema-id").and_then(Value::as_i64) == current)
        });
        let mut columns = Vec::new();
        let fields = schema
            .and_then(|s| s.get("fields"))
            .and_then(Value::as_array);
        for field in fields.into_iter().flatten() {
            let Some(name) = field.get("name").and_then(Value::as_str) else {
                continue;
            };
            let ty = column_type(field.get("type").unwrap_or(&Value::Null));
            columns.push((name.to_string(), ty));
        }
        TableColumns { columns }
    }

    /// The column a reference names: an exact match first, else the only
    /// case-insensitive one. Returns its schema spelling and class.
    pub fn resolve(&self, name: &str) -> Option<(&str, ColumnType)> {
        if let Some((n, t)) = self.columns.iter().find(|(n, _)| n == name) {
            return Some((n.as_str(), *t));
        }
        let mut matches = self
            .columns
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name));
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some((first.0.as_str(), first.1))
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_current_schema() {
        let m = json!({
            "current-schema-id": 1,
            "schemas": [
                {"schema-id": 0, "fields": [{"id": 1, "name": "old", "type": "int"}]},
                {"schema-id": 1, "fields": [
                    {"id": 1, "name": "id", "type": "long"},
                    {"id": 2, "name": "Region", "type": "string"},
                    {"id": 3, "name": "price", "type": "decimal(10,2)"},
                    {"id": 4, "name": "tags", "type": {"type": "list"}}
                ]}
            ]
        });
        let cols = TableColumns::from_iceberg_metadata(Some(&m));
        assert_eq!(cols.resolve("id"), Some(("id", ColumnType::Number)));
        assert_eq!(cols.resolve("region"), Some(("Region", ColumnType::Text)));
        assert_eq!(cols.resolve("price"), Some(("price", ColumnType::Number)));
        assert_eq!(cols.resolve("tags"), Some(("tags", ColumnType::Other)));
        assert_eq!(cols.resolve("old"), None);
        assert!(TableColumns::from_iceberg_metadata(None).is_empty());
    }
}
