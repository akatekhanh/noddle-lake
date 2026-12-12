//! Lists a foreign catalog's remote database (ADR-032) with DuckDB: a fresh
//! in-memory connection with the early lockdown (no persistent secrets, no
//! community extensions, no autoload or autoinstall), the pinned scanner,
//! a TEMPORARY secret and a READ_ONLY ATTACH, then one query over
//! `duckdb_columns()`. Only names and types come back; the password never
//! appears in an error.

use std::collections::BTreeMap;

use lake_worker::federation::{self, ForeignAttach};

use crate::ports::foreign::{ListedColumn, ListedSchema, ListedTable, RemoteLister};

/// The early lockdown, as the worker's (session::lockdown EARLY).
const EARLY: &[&str] = &[
    "SET allow_persistent_secrets = false",
    "SET allow_community_extensions = false",
    "SET autoinstall_known_extensions = false",
    "SET autoload_known_extensions = false",
];

pub struct DuckDbLister {
    extension_dir: Option<String>,
}

impl DuckDbLister {
    pub fn new(extension_dir: Option<String>) -> Self {
        Self { extension_dir }
    }
}

type Row = (String, String, String, String, bool);

fn list_blocking(attach: &ForeignAttach, extension_dir: Option<&str>) -> Result<Vec<Row>, String> {
    let redact = |e: duckdb::Error| attach.redact(&e.to_string());
    let conn = duckdb::Connection::open_in_memory().map_err(redact)?;
    for sql in EARLY {
        // Some builds take these at startup only; the extension step still
        // names the scanner explicitly.
        let _ = conn.execute_batch(sql);
    }
    for step in federation::steps(std::slice::from_ref(attach), extension_dir) {
        conn.execute_batch(&step.sql)
            .map_err(|e| format!("{}: {}", step.label, redact(e)))?;
    }
    let mut stmt = conn.prepare(&attach.listing_sql()).map_err(redact)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<bool>>(4)?.unwrap_or(true),
            ))
        })
        .map_err(redact)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(redact)
}

/// Rows ordered by schema, table and column position, grouped.
fn group(rows: Vec<Row>) -> Vec<ListedSchema> {
    let mut schemas: BTreeMap<String, BTreeMap<String, Vec<ListedColumn>>> = BTreeMap::new();
    for (schema, table, column, data_type, nullable) in rows {
        schemas
            .entry(schema)
            .or_default()
            .entry(table)
            .or_default()
            .push(ListedColumn {
                name: column,
                data_type,
                nullable,
            });
    }
    schemas
        .into_iter()
        .map(|(name, tables)| ListedSchema {
            name,
            tables: tables
                .into_iter()
                .map(|(name, columns)| ListedTable { name, columns })
                .collect(),
        })
        .collect()
}

#[async_trait::async_trait]
impl RemoteLister for DuckDbLister {
    async fn list(&self, attach: ForeignAttach) -> Result<Vec<ListedSchema>, String> {
        let dir = self.extension_dir.clone();
        let rows = tokio::task::spawn_blocking(move || list_blocking(&attach, dir.as_deref()))
            .await
            .map_err(|e| e.to_string())??;
        Ok(group(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_columns_by_schema_and_table_in_order() {
        let row = |s: &str, t: &str, c: &str| {
            (
                s.to_string(),
                t.to_string(),
                c.to_string(),
                "INTEGER".to_string(),
                true,
            )
        };
        let out = group(vec![
            row("public", "orders", "id"),
            row("public", "orders", "amount"),
            row("crm", "people", "id"),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name, "crm");
        let orders = &out[1].tables[0];
        assert_eq!(orders.name, "orders");
        let names: Vec<&str> = orders.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["id", "amount"]);
    }

    /// A live check against a Postgres: `LAKE_FED_TEST_{HOST,PORT,USER,
    /// PASSWORD,DATABASE}`; INSTALL postgres needs the extension staged or
    /// network access.
    #[tokio::test]
    #[ignore = "needs a Postgres (LAKE_FED_TEST_*) and the postgres extension"]
    async fn lists_and_reads_a_live_postgres() {
        use crate::adapters::duckdb::DuckDbEngine;
        use crate::ports::warehouse::{Cancel, EngineRun, WarehouseEngine};
        let var = |k: &str| std::env::var(format!("LAKE_FED_TEST_{k}")).unwrap_or_default();
        let options = BTreeMap::from([
            ("host".to_string(), var("HOST")),
            ("port".to_string(), var("PORT")),
            ("user".to_string(), var("USER")),
        ]);
        let password = Some(var("PASSWORD"));
        let attach = |alias: &str| {
            ForeignAttach::new(
                alias,
                "POSTGRESQL",
                &options,
                &var("DATABASE"),
                password.clone(),
            )
            .unwrap()
        };
        let listed = DuckDbLister::new(None)
            .list(attach("lake_listing"))
            .await
            .unwrap();
        let schema = listed
            .iter()
            .find(|s| !s.tables.is_empty())
            .expect("a table");
        let table = &schema.tables[0];
        let engine = DuckDbEngine::new("http://m.invalid", "s3://", None, std::env::temp_dir());
        let run = EngineRun {
            sql: format!(
                "SELECT count(*) FROM \"lake_fed\".\"{}\".\"{}\"",
                schema.name, table.name
            ),
            catalogs: vec![],
            foreign: vec![attach("lake_fed")],
            catalog_token: String::new(),
            row_limit: 10,
            threads: None,
            memory_gb: None,
        };
        let out = engine.run(run.clone(), Cancel::default()).await.unwrap();
        assert_eq!(out.rows.rows.len(), 1);
        // Locked after the attach: the statement cannot attach anything else.
        let mut other = run;
        other.sql = "ATTACH 'dbname=x' AS y (TYPE postgres)".into();
        assert!(engine.run(other, Cancel::default()).await.is_err());
    }
}
