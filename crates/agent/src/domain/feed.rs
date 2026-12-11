//! The lake side of a change feed (business-spec oltp, AC-OLTP-02): DuckDB
//! SQL that applies one planned batch to the Iceberg target as one commit.
//!
//! Where the applied LSN lives: DuckDB cannot add a custom property to the
//! snapshot summary it writes, so the feed keeps its LSN in the table
//! property `noddle.change-feed.lsn` and sets it with
//! `set_iceberg_table_properties` inside the same transaction as the MERGE.
//! DuckDB sends both as one Iceberg commit (one metadata version: the new
//! snapshot and the property land together or not at all), so the property
//! always names the last source transaction the table's current snapshot
//! contains.
//!
//! Backfill (AC-OLTP-04): the first run copies the source's rows, read in a
//! snapshot taken after the slot exists, in batches; the first batch's
//! commit deletes what the table held, the last one also records the slot in
//! `noddle.change-feed.slot` and resets the LSN to 0/0, so the slot's whole
//! backlog is then applied on top. A table holding another slot's marker (or
//! none) is backfilled again from scratch.

use std::collections::BTreeMap;

use lake_oltp::domain::{FeedBatch, RowChange};
use lake_oltp::ports::SourceRow;

use super::serving::SourceColumn;

/// Table property holding the end LSN of the last applied source transaction.
pub const LSN_PROPERTY: &str = "noddle.change-feed.lsn";

/// Table property naming the slot whose backfill the table holds.
pub const SLOT_PROPERTY: &str = "noddle.change-feed.slot";

/// The op column of the change rows; no source column may use the name.
const OP_COLUMN: &str = "__noddle_op";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum FeedRuleError {
    #[error("lake table must be {catalog}.<schema>.<table> with plain names, not {name:?}")]
    BadTable { name: String, catalog: String },
    #[error("source column {0} does not exist in the lake table")]
    MissingColumn(String),
    #[error("source column name {0} is reserved")]
    ReservedColumn(String),
}

/// A DuckDB double-quoted identifier.
pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A DuckDB single-quoted string literal.
pub fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The feed's target inside the worker's attached catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LakeTable {
    pub schema: String,
    pub table: String,
}

impl LakeTable {
    /// `catalog.schema.table`, where the catalog is the job's.
    pub fn parse(full_name: &str, catalog: &str) -> Result<Self, FeedRuleError> {
        let bad = || FeedRuleError::BadTable {
            name: full_name.to_string(),
            catalog: catalog.to_string(),
        };
        let parts: Vec<&str> = full_name.split('.').collect();
        let [cat, schema, table] = parts.as_slice() else {
            return Err(bad());
        };
        if *cat != catalog || !plain(schema) || !plain(table) {
            return Err(bad());
        }
        Ok(LakeTable {
            schema: (*schema).to_string(),
            table: (*table).to_string(),
        })
    }

    fn quoted(&self, alias: &str) -> String {
        format!(
            "{}.{}.{}",
            ident(alias),
            ident(&self.schema),
            ident(&self.table)
        )
    }

    /// What the Iceberg table functions take: `alias.schema.table`.
    fn dotted(&self, alias: &str) -> String {
        format!("{alias}.{}.{}", self.schema, self.table)
    }
}

/// Worker statements whose rows the agent reads back: 0 = the target's
/// columns (DESCRIBE), 1 = its `noddle.*` table properties (key, value).
/// Schema and properties only; never row values.
pub fn describe_statements(alias: &str, table: &LakeTable) -> Vec<String> {
    vec![
        format!("DESCRIBE SELECT * FROM {}", table.quoted(alias)),
        format!(
            "SELECT key, value FROM iceberg_table_properties({}) WHERE key LIKE 'noddle.%'",
            literal(&table.dotted(alias))
        ),
    ]
}

/// The statements of one apply: [DELETE all,] [MERGE,] set the LSN property.
/// Run in one transaction, they are one Iceberg commit.
pub fn apply_statements(
    alias: &str,
    table: &LakeTable,
    target: &[SourceColumn],
    batch: &FeedBatch,
) -> Result<Vec<String>, FeedRuleError> {
    let mut statements = Vec::new();
    if batch.truncate {
        statements.push(format!("DELETE FROM {}", table.quoted(alias)));
    }
    if !batch.rows.is_empty() {
        let types = column_types(target, &batch.columns)?;
        statements.push(merge(alias, table, &types, batch));
    }
    statements.push(format!(
        "SELECT * FROM set_iceberg_table_properties({}, {{{}: {}}})",
        literal(&table.dotted(alias)),
        literal(LSN_PROPERTY),
        literal(&batch.commit_lsn.to_string())
    ));
    Ok(statements)
}

/// (source column, lake type) for every source column, matched by name
/// without regard to case, as DuckDB resolves names.
fn column_types(
    target: &[SourceColumn],
    source: &[String],
) -> Result<Vec<(String, String)>, FeedRuleError> {
    let mut typed = Vec::with_capacity(source.len());
    for name in source {
        if name.eq_ignore_ascii_case(OP_COLUMN) {
            return Err(FeedRuleError::ReservedColumn(name.clone()));
        }
        let column = target
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| FeedRuleError::MissingColumn(name.clone()))?;
        typed.push((name.clone(), column.duckdb_type.clone()));
    }
    Ok(typed)
}

fn cast(value: Option<&str>, duckdb_type: &str) -> String {
    match value {
        Some(text) => format!("CAST({} AS {duckdb_type})", literal(text)),
        None => format!("CAST(NULL AS {duckdb_type})"),
    }
}

/// One VALUES row: every source column, then the op ('U' upsert, 'D' delete).
fn values_row(types: &[(String, String)], change: &RowChange) -> String {
    let mut cells = Vec::with_capacity(types.len() + 1);
    let op = match change {
        RowChange::Upsert(row) => {
            for (name, duckdb_type) in types {
                let value = row
                    .iter()
                    .find(|(c, _)| c == name)
                    .and_then(|(_, v)| v.as_deref());
                cells.push(cast(value, duckdb_type));
            }
            "U"
        }
        RowChange::Delete(key) => {
            for (name, duckdb_type) in types {
                let value = key.iter().find(|(c, _)| c == name).map(|(_, v)| v.as_str());
                cells.push(cast(value, duckdb_type));
            }
            "D"
        }
    };
    cells.push(literal(op));
    format!("({})", cells.join(", "))
}

fn merge(alias: &str, table: &LakeTable, types: &[(String, String)], batch: &FeedBatch) -> String {
    let mut rows = Vec::with_capacity(batch.rows.len());
    for change in batch.rows.values() {
        rows.push(values_row(types, change));
    }
    let mut names: Vec<String> = types.iter().map(|(n, _)| ident(n)).collect();
    names.push(ident(OP_COLUMN));
    let on: Vec<String> = batch
        .key_columns
        .iter()
        .map(|k| format!("target.{0} = change.{0}", ident(k)))
        .collect();
    let op = format!("change.{}", ident(OP_COLUMN));
    let mut sql = format!(
        "MERGE INTO {} AS target USING (VALUES {}) AS change({}) ON {} \
         WHEN MATCHED AND {op} = 'D' THEN DELETE ",
        table.quoted(alias),
        rows.join(", "),
        names.join(", "),
        on.join(" AND ")
    );
    let updates: Vec<String> = types
        .iter()
        .filter(|(n, _)| !batch.key_columns.contains(n))
        .map(|(n, _)| format!("{0} = change.{0}", ident(n)))
        .collect();
    if !updates.is_empty() {
        sql.push_str(&format!(
            "WHEN MATCHED THEN UPDATE SET {} ",
            updates.join(", ")
        ));
    }
    let columns: Vec<String> = types.iter().map(|(n, _)| ident(n)).collect();
    let inserted: Vec<String> = types
        .iter()
        .map(|(n, _)| format!("change.{}", ident(n)))
        .collect();
    sql.push_str(&format!(
        "WHEN NOT MATCHED AND {op} = 'U' THEN INSERT ({}) VALUES ({})",
        columns.join(", "),
        inserted.join(", ")
    ));
    sql
}

/// Whether this run copies the source first: the run was asked to (a new
/// feed) and the table does not hold this slot's finished backfill yet, so
/// a retried or doubled first run copies once.
pub fn needs_backfill(properties: &BTreeMap<String, String>, slot: &str, asked: bool) -> bool {
    asked && properties.get(SLOT_PROPERTY).map(String::as_str) != Some(slot)
}

/// One backfill batch, run as one commit: the first batch starts with
/// DELETE (the table must equal the source, also after a restarted
/// backfill); the last one ends with the marker (`done`).
pub struct BackfillBatch<'a> {
    pub columns: &'a [String],
    pub rows: &'a [SourceRow],
    pub first: bool,
    /// `Some(slot)` on the last batch.
    pub done: Option<&'a str>,
}

pub fn backfill_statements(
    alias: &str,
    table: &LakeTable,
    target: &[SourceColumn],
    batch: &BackfillBatch<'_>,
) -> Result<Vec<String>, FeedRuleError> {
    let types = column_types(target, batch.columns)?;
    let mut statements = Vec::new();
    if batch.first {
        statements.push(format!("DELETE FROM {}", table.quoted(alias)));
    }
    if !batch.rows.is_empty() {
        statements.push(insert(alias, table, &types, batch.rows));
    }
    if let Some(slot) = batch.done {
        statements.push(format!(
            "SELECT * FROM set_iceberg_table_properties({}, {{{}: {}, {}: {}}})",
            literal(&table.dotted(alias)),
            literal(SLOT_PROPERTY),
            literal(slot),
            literal(LSN_PROPERTY),
            literal(&lake_oltp::domain::Lsn::ZERO.to_string())
        ));
    }
    Ok(statements)
}

fn insert(
    alias: &str,
    table: &LakeTable,
    types: &[(String, String)],
    rows: &[SourceRow],
) -> String {
    let mut values = Vec::with_capacity(rows.len());
    for row in rows {
        let cells: Vec<String> = types
            .iter()
            .enumerate()
            .map(|(i, (_, t))| cast(row.get(i).and_then(Option::as_deref), t))
            .collect();
        values.push(format!("({})", cells.join(", ")));
    }
    let names: Vec<String> = types.iter().map(|(n, _)| ident(n)).collect();
    format!(
        "INSERT INTO {} ({}) VALUES {}",
        table.quoted(alias),
        names.join(", "),
        values.join(", ")
    )
}

/// The committed LSN from the target's properties (none yet: zero).
pub fn committed_lsn(
    properties: &BTreeMap<String, String>,
) -> Result<lake_oltp::domain::Lsn, lake_oltp::domain::DomainError> {
    match properties.get(LSN_PROPERTY) {
        Some(text) => lake_oltp::domain::Lsn::parse(text),
        None => Ok(lake_oltp::domain::Lsn::ZERO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_oltp::domain::Lsn;

    fn target() -> Vec<SourceColumn> {
        let col = |name: &str, t: &str| SourceColumn {
            name: name.into(),
            duckdb_type: t.into(),
            nullable: true,
        };
        vec![col("id", "INTEGER"), col("v", "VARCHAR")]
    }

    fn batch() -> FeedBatch {
        let mut b = FeedBatch {
            columns: vec!["id".into(), "v".into()],
            key_columns: vec!["id".into()],
            commit_lsn: Lsn(0x200),
            ..FeedBatch::default()
        };
        b.rows.insert(
            vec!["1".into()],
            RowChange::Upsert(vec![
                ("id".into(), Some("1".into())),
                ("v".into(), Some("it's".into())),
            ]),
        );
        b.rows.insert(
            vec!["2".into()],
            RowChange::Delete(vec![("id".into(), "2".into())]),
        );
        b
    }

    // covers("AC-OLTP-02")
    #[test]
    fn one_merge_and_the_lsn_in_one_commit() {
        let table = LakeTable::parse("sales.s1.orders", "sales").unwrap();
        let sql = apply_statements("lake", &table, &target(), &batch()).unwrap();
        assert_eq!(sql.len(), 2);
        assert!(
            sql[0].starts_with("MERGE INTO \"lake\".\"s1\".\"orders\" AS target USING (VALUES ")
        );
        assert!(sql[0].contains("(CAST('1' AS INTEGER), CAST('it''s' AS VARCHAR), 'U')"));
        assert!(sql[0].contains("(CAST('2' AS INTEGER), CAST(NULL AS VARCHAR), 'D')"));
        assert!(sql[0].contains("ON target.\"id\" = change.\"id\""));
        assert!(sql[0].contains("WHEN MATCHED THEN UPDATE SET \"v\" = change.\"v\""));
        assert_eq!(
            sql[1],
            "SELECT * FROM set_iceberg_table_properties('lake.s1.orders', {'noddle.change-feed.lsn': '0/200'})"
        );
        let mut truncated = batch();
        truncated.truncate = true;
        truncated.rows.clear();
        let sql = apply_statements("lake", &table, &target(), &truncated).unwrap();
        assert_eq!(sql[0], "DELETE FROM \"lake\".\"s1\".\"orders\"");
        assert_eq!(sql.len(), 2);
    }

    #[test]
    fn refuses_unknown_columns_and_foreign_catalogs() {
        let table = LakeTable::parse("sales.s1.orders", "sales").unwrap();
        let mut b = batch();
        b.columns.push("extra".into());
        assert_eq!(
            apply_statements("lake", &table, &target(), &b),
            Err(FeedRuleError::MissingColumn("extra".into()))
        );
        assert!(LakeTable::parse("other.s1.orders", "sales").is_err());
        assert!(LakeTable::parse("sales.s1.o'x", "sales").is_err());
        let props = [(LSN_PROPERTY.to_string(), "0/2A".to_string())].into();
        assert_eq!(committed_lsn(&props).unwrap(), Lsn(0x2A));
        assert_eq!(committed_lsn(&Default::default()).unwrap(), Lsn::ZERO);
    }

    // covers("AC-OLTP-04")
    #[test]
    fn a_backfill_deletes_first_inserts_in_batches_and_marks_the_slot_last() {
        let table = LakeTable::parse("sales.s1.orders", "sales").unwrap();
        let columns = vec!["id".to_string(), "v".to_string()];
        let rows = vec![
            vec![Some("1".to_string()), Some("it's".to_string())],
            vec![Some("2".to_string()), None],
        ];
        let batch = BackfillBatch {
            columns: &columns,
            rows: &rows,
            first: true,
            done: None,
        };
        let sql = backfill_statements("lake", &table, &target(), &batch).unwrap();
        assert_eq!(sql[0], "DELETE FROM \"lake\".\"s1\".\"orders\"");
        assert_eq!(
            sql[1],
            "INSERT INTO \"lake\".\"s1\".\"orders\" (\"id\", \"v\") VALUES \
             (CAST('1' AS INTEGER), CAST('it''s' AS VARCHAR)), (CAST('2' AS INTEGER), CAST(NULL AS VARCHAR))"
        );
        assert_eq!(sql.len(), 2);
        let last = BackfillBatch {
            columns: &columns,
            rows: &[],
            first: false,
            done: Some("noddle_feed_1"),
        };
        let sql = backfill_statements("lake", &table, &target(), &last).unwrap();
        assert_eq!(
            sql,
            vec![
                "SELECT * FROM set_iceberg_table_properties('lake.s1.orders', \
                 {'noddle.change-feed.slot': 'noddle_feed_1', 'noddle.change-feed.lsn': '0/0'})"
            ]
        );
        let extra = vec!["id".to_string(), "nope".to_string()];
        let bad = BackfillBatch {
            columns: &extra,
            ..last
        };
        assert!(backfill_statements("lake", &table, &target(), &bad).is_err());
    }

    // covers("AC-OLTP-04")
    #[test]
    fn a_table_is_backfilled_once_per_slot_and_only_when_asked() {
        let mut props = BTreeMap::new();
        assert!(needs_backfill(&props, "noddle_feed_1", true));
        assert!(!needs_backfill(&props, "noddle_feed_1", false));
        props.insert(SLOT_PROPERTY.to_string(), "noddle_feed_0".to_string());
        assert!(
            needs_backfill(&props, "noddle_feed_1", true),
            "an older feed's table"
        );
        props.insert(SLOT_PROPERTY.to_string(), "noddle_feed_1".to_string());
        assert!(
            !needs_backfill(&props, "noddle_feed_1", true),
            "already copied"
        );
    }

    #[test]
    fn describe_reads_schema_and_noddle_properties_only() {
        let table = LakeTable::parse("c.s.t", "c").unwrap();
        let sql = describe_statements("lake", &table);
        assert_eq!(sql[0], "DESCRIBE SELECT * FROM \"lake\".\"s\".\"t\"");
        assert!(sql[1].contains("iceberg_table_properties('lake.s.t')"));
    }
}
