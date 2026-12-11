//! Snapshot export (ADR-007, sync_worker): one lake table read at exactly
//! one Iceberg snapshot and written to a local file the data-plane agent
//! loads into the serving engine (Parquet) or into an OLTP Postgres table
//! (CSV, when the path ends in `.csv`: no header, NULL written as `\N`, the
//! form Postgres `COPY ... (FORMAT csv, NULL '\N')` reads). Pure: renders the
//! job's statements.
//!
//! Statement order is part of the output contract the agent reads:
//!   0  DESCRIBE    one row per column (column_name, column_type, null)
//!   1  row count   one row {row_count}
//!   2  COPY        writes the file

use crate::sql::{ident, literal};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSpec {
    /// `schema.table` inside the attached catalog.
    pub schema: String,
    pub table: String,
    pub snapshot_id: i64,
    /// Parquet file to write; its directory must be the worker's temp dir or
    /// another directory the session allows.
    pub path: PathBuf,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ExportError {
    #[error(
        "export table must be <schema>.<table> or <catalog>.<schema>.<table> in catalog {catalog}: {name}"
    )]
    BadTableName { name: String, catalog: String },
}

impl ExportSpec {
    /// Accepts `schema.table`, or `catalog.schema.table` when the catalog is
    /// the one the worker attaches.
    pub fn parse_table(name: &str, catalog: &str) -> Result<(String, String), ExportError> {
        let parts: Vec<&str> = name.split('.').collect();
        let bad = || ExportError::BadTableName {
            name: name.to_string(),
            catalog: catalog.to_string(),
        };
        let (schema, table) = match parts.as_slice() {
            [schema, table] => (*schema, *table),
            [cat, schema, table] if *cat == catalog => (*schema, *table),
            _ => return Err(bad()),
        };
        if schema.is_empty() || table.is_empty() {
            return Err(bad());
        }
        Ok((schema.to_string(), table.to_string()))
    }

    /// `<alias>.<schema>.<table> AT (VERSION => <snapshot>)`
    fn source(&self, alias: &str) -> String {
        format!(
            "{}.{}.{} AT (VERSION => {})",
            ident(alias),
            ident(&self.schema),
            ident(&self.table),
            self.snapshot_id
        )
    }

    /// COPY options for the file named by `path`.
    fn format(&self) -> &'static str {
        let csv = self
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        if csv {
            "FORMAT csv, HEADER false, NULLSTR '\\N'"
        } else {
            "FORMAT parquet"
        }
    }

    pub fn statements(&self, alias: &str) -> Vec<String> {
        let source = self.source(alias);
        let path = literal(&self.path.display().to_string());
        vec![
            format!("DESCRIBE SELECT * FROM {source}"),
            format!("SELECT count(*) AS row_count FROM {source}"),
            format!(
                "COPY (SELECT * FROM {source}) TO {path} ({})",
                self.format()
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_snapshot_pinned_statements() {
        let spec = ExportSpec {
            schema: "s1".into(),
            table: "orders".into(),
            snapshot_id: 42,
            path: PathBuf::from("/tmp/job/mart.parquet"),
        };
        let sql = spec.statements("lake");
        assert_eq!(
            sql[0],
            "DESCRIBE SELECT * FROM \"lake\".\"s1\".\"orders\" AT (VERSION => 42)"
        );
        assert!(sql[1].starts_with("SELECT count(*) AS row_count FROM"));
        assert_eq!(
            sql[2],
            "COPY (SELECT * FROM \"lake\".\"s1\".\"orders\" AT (VERSION => 42)) \
             TO '/tmp/job/mart.parquet' (FORMAT parquet)"
        );
    }

    #[test]
    fn a_csv_path_exports_csv_for_postgres_copy() {
        let spec = ExportSpec {
            schema: "s1".into(),
            table: "orders".into(),
            snapshot_id: 42,
            path: PathBuf::from("/tmp/job/synced.csv"),
        };
        assert!(
            spec.statements("lake")[2]
                .ends_with("TO '/tmp/job/synced.csv' (FORMAT csv, HEADER false, NULLSTR '\\N')")
        );
    }

    #[test]
    fn table_names_stay_inside_the_attached_catalog() {
        let ok = ExportSpec::parse_table("sales.s1.orders", "sales");
        assert_eq!(ok, Ok(("s1".into(), "orders".into())));
        assert_eq!(
            ExportSpec::parse_table("s1.orders", "sales"),
            Ok(("s1".into(), "orders".into()))
        );
        assert!(ExportSpec::parse_table("other.s1.orders", "sales").is_err());
        assert!(ExportSpec::parse_table("orders", "sales").is_err());
        assert!(ExportSpec::parse_table("s1.", "sales").is_err());
    }
}
