//! Lake column types (as DuckDB describes an exported snapshot) to Postgres
//! column types for a synced table. A type with no faithful text round trip
//! through CSV is refused rather than guessed.

use super::DomainError;

/// One column of a synced table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgColumn {
    pub name: String,
    pub pg_type: String,
}

/// The Postgres type that holds every value of `duckdb_type`.
pub fn postgres_type(duckdb_type: &str) -> Result<String, DomainError> {
    let upper = duckdb_type.trim().to_ascii_uppercase();
    if let Some(args) = upper
        .strip_prefix("DECIMAL(")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        return Ok(format!("numeric({args})"));
    }
    let mapped = match upper.as_str() {
        "BOOLEAN" => "boolean",
        "TINYINT" | "SMALLINT" | "UTINYINT" => "smallint",
        "INTEGER" | "USMALLINT" => "integer",
        "BIGINT" | "UINTEGER" => "bigint",
        "HUGEINT" | "UBIGINT" | "UHUGEINT" => "numeric",
        "FLOAT" => "real",
        "DOUBLE" => "double precision",
        "VARCHAR" => "text",
        "UUID" => "uuid",
        "DATE" => "date",
        "TIME" => "time",
        "TIMESTAMP" => "timestamp",
        "TIMESTAMP WITH TIME ZONE" => "timestamptz",
        _ => {
            return Err(DomainError::Invalid(format!(
                "lake type {duckdb_type} cannot be synced to Postgres yet"
            )));
        }
    };
    Ok(mapped.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_scalar_types_and_refuses_the_rest() {
        assert_eq!(postgres_type("INTEGER").unwrap(), "integer");
        assert_eq!(postgres_type("decimal(10,2)").unwrap(), "numeric(10,2)");
        assert_eq!(
            postgres_type("TIMESTAMP WITH TIME ZONE").unwrap(),
            "timestamptz"
        );
        assert_eq!(postgres_type("UBIGINT").unwrap(), "numeric");
        for bad in [
            "BLOB",
            "INTEGER[]",
            "STRUCT(a INTEGER)",
            "MAP(VARCHAR, INTEGER)",
        ] {
            assert!(postgres_type(bad).is_err(), "{bad}");
        }
    }
}
