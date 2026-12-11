//! Serving-engine rules (ADR-007): names, column types and the mart comment.
//! Shared interface: mart `<mart name>` of workspace W lives at
//! `ws_<W without dashes>.<mart name>`, read by user `ws_<W without dashes>_ro`.

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ServingRuleError {
    #[error("workspace id is not a UUID: {0}")]
    BadWorkspace(String),
    #[error("mart table name must be letters, digits and underscores (max 128), not {0:?}")]
    BadTableName(String),
    #[error("column {column}: type {duckdb_type} cannot be served yet")]
    UnsupportedType { column: String, duckdb_type: String },
}

/// The per-workspace serving database and its read-only user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceDatabase {
    /// `ws_<uuid without dashes>`
    pub database: String,
    /// `ws_<uuid without dashes>_ro`
    pub reader: String,
}

impl WorkspaceDatabase {
    pub fn for_workspace(workspace_id: &str) -> Result<Self, ServingRuleError> {
        let id = uuid::Uuid::parse_str(workspace_id)
            .map_err(|_| ServingRuleError::BadWorkspace(workspace_id.to_string()))?;
        let database = format!("ws_{}", id.simple());
        Ok(Self {
            reader: format!("{database}_ro"),
            database,
        })
    }
}

/// A serving table name: a plain identifier, so it never needs quoting tricks.
pub fn check_table_name(name: &str) -> Result<(), ServingRuleError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if first_ok && rest_ok && name.len() <= 128 {
        Ok(())
    } else {
        Err(ServingRuleError::BadTableName(name.to_string()))
    }
}

/// One column of the exported snapshot, as DuckDB describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceColumn {
    pub name: String,
    pub duckdb_type: String,
    pub nullable: bool,
}

/// One column of the serving table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServingColumn {
    pub name: String,
    pub clickhouse_type: String,
}

/// DuckDB type -> ClickHouse type for a Parquet load. Unknown types are
/// refused rather than guessed.
pub fn serving_column(column: &SourceColumn) -> Result<ServingColumn, ServingRuleError> {
    let base =
        clickhouse_type(&column.duckdb_type).ok_or_else(|| ServingRuleError::UnsupportedType {
            column: column.name.clone(),
            duckdb_type: column.duckdb_type.clone(),
        })?;
    let clickhouse_type = if column.nullable {
        format!("Nullable({base})")
    } else {
        base
    };
    Ok(ServingColumn {
        name: column.name.clone(),
        clickhouse_type,
    })
}

fn clickhouse_type(duckdb_type: &str) -> Option<String> {
    let upper = duckdb_type.trim().to_ascii_uppercase();
    if let Some(args) = upper
        .strip_prefix("DECIMAL(")
        .and_then(|r| r.strip_suffix(')'))
    {
        return Some(format!("Decimal({args})"));
    }
    let mapped = match upper.as_str() {
        "BOOLEAN" => "Bool",
        "TINYINT" => "Int8",
        "SMALLINT" => "Int16",
        "INTEGER" => "Int32",
        "BIGINT" => "Int64",
        "HUGEINT" => "Int128",
        "UTINYINT" => "UInt8",
        "USMALLINT" => "UInt16",
        "UINTEGER" => "UInt32",
        "UBIGINT" => "UInt64",
        "FLOAT" => "Float32",
        "DOUBLE" => "Float64",
        "VARCHAR" | "BLOB" => "String",
        "UUID" => "UUID",
        "DATE" => "Date32",
        "TIMESTAMP" => "DateTime64(6)",
        "TIMESTAMP WITH TIME ZONE" => "DateTime64(6, 'UTC')",
        _ => return None,
    };
    Some(mapped.to_string())
}

/// The serving table's COMMENT: where it came from. The query gateway reads
/// it to find the lake table whose SELECT privilege guards the mart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MartComment {
    pub source_table_id: String,
    pub snapshot_id: i64,
}

impl MartComment {
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "source_table_id": self.source_table_id,
            "snapshot_id": self.snapshot_id,
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_shared_interface() {
        let ws = WorkspaceDatabase::for_workspace("0b1c2d3e-0000-4000-8000-00000000abcd").unwrap();
        assert_eq!(ws.database, "ws_0b1c2d3e00004000800000000000abcd");
        assert_eq!(ws.reader, "ws_0b1c2d3e00004000800000000000abcd_ro");
        assert!(WorkspaceDatabase::for_workspace("ws; DROP").is_err());
    }

    #[test]
    fn table_names_are_plain_identifiers() {
        assert!(check_table_name("daily_sales_2026").is_ok());
        for bad in ["", "1x", "a-b", "a.b", "a`b", &"x".repeat(129)] {
            assert!(check_table_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn maps_types_and_nullability() {
        let col = |t: &str, nullable| SourceColumn {
            name: "c".into(),
            duckdb_type: t.into(),
            nullable,
        };
        let ch = |t, n| serving_column(&col(t, n)).unwrap().clickhouse_type;
        assert_eq!(ch("INTEGER", false), "Int32");
        assert_eq!(ch("VARCHAR", true), "Nullable(String)");
        assert_eq!(ch("DECIMAL(10,2)", true), "Nullable(Decimal(10,2))");
        assert_eq!(ch("TIMESTAMP", false), "DateTime64(6)");
        assert!(serving_column(&col("STRUCT(a INTEGER)", true)).is_err());
    }

    #[test]
    fn comment_is_json_with_the_source() {
        let c = MartComment {
            source_table_id: "t-1".into(),
            snapshot_id: 7_727_602_298_901_777_986,
        };
        let back: MartComment = serde_json::from_str(&c.to_json()).unwrap();
        assert_eq!(back, c);
    }
}
