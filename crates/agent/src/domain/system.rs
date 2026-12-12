//! System tables (business-spec system_catalog, agent.proto SystemExport):
//! one batch of the platform's own records, validated and rendered as the
//! DuckDB statements that create the schema and the table when missing, add
//! the columns an older table lacks, and merge the batch on the table's key.
//!
//! Schema evolution: tables earlier exports created lack the columns
//! business-spec added since (lakeflow.job_runs: workflow_id,
//! workflow_run_id), so every non-key column is added nullable with `ADD
//! COLUMN IF NOT EXISTS` before the MERGE. DuckDB's Iceberg catalog commits
//! a schema only for a missing column, so a replay still changes nothing.
//! Keys are fixed at creation; a changed type is not altered.
//!
//! Injection: names must be lowercase plain identifiers and are quoted
//! anyway; every value is rendered from a parsed, typed cell. Strings are
//! single-quoted with quotes doubled (DuckDB literals have no backslash
//! escapes), numbers and booleans come from their parsed form, timestamps
//! are re-rendered in UTC from the parsed instant. So no input text reaches
//! the SQL outside a string literal.
//!
//! M2: errors name rows by position and columns by name, never a value.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::feed::{ident, literal};

/// The reserved principal export jobs run as (business-spec identity.rules).
pub const SYSTEM_PRINCIPAL: &str = "system";

/// Longest accepted table, schema or column name.
const MAX_NAME: usize = 128;

/// agent.proto SystemColumn, as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemColumn {
    pub name: String,
    pub column_type: String,
}

/// agent.proto SystemExport, as sent; `SystemBatch::parse` validates it.
#[derive(Clone, PartialEq, Eq)]
pub struct SystemExport {
    /// `<schema>.<table>` inside the job's catalog.
    pub table: String,
    pub columns: Vec<SystemColumn>,
    pub key_columns: Vec<String>,
    /// JSON array of objects keyed by column name (M2: never printed).
    pub rows_json: String,
}

impl std::fmt::Debug for SystemExport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemExport")
            .field("table", &self.table)
            .field("columns", &self.columns)
            .field("key_columns", &self.key_columns)
            .field("rows_json_bytes", &self.rows_json.len())
            .finish()
    }
}

/// Why a batch cannot be exported. Never carries a row value.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SystemExportError {
    #[error("system table must be <schema>.<table> with lowercase plain names, not {0}")]
    BadTable(String),
    #[error("system table declares no columns")]
    NoColumns,
    #[error("column name {0} is not a lowercase plain name")]
    BadColumnName(String),
    #[error("column {0} is declared twice")]
    DuplicateColumn(String),
    #[error("column {column} has unsupported type {kind}")]
    BadType { column: String, kind: String },
    #[error("system table declares no key columns")]
    NoKey,
    #[error("key column {0} is not a column of the table")]
    UnknownKey(String),
    #[error("key column {0} is listed twice")]
    DuplicateKey(String),
    #[error("rows_json is not valid JSON (line {line}, column {column})")]
    BadJson { line: usize, column: usize },
    #[error("rows_json must be a non-empty JSON array")]
    NotRows,
    #[error("row {0} is not a JSON object")]
    RowNotObject(usize),
    #[error("row {row} has a field that is not a column: {field}")]
    UnknownField { row: usize, field: String },
    #[error("row {row}, column {column}: expected {expected}")]
    BadValue {
        row: usize,
        column: String,
        expected: &'static str,
    },
    #[error("row {row}: key column {column} is null")]
    NullKey { row: usize, column: String },
}

/// A system-table column type (agent.proto SystemColumn.type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnType {
    String,
    Long,
    Int,
    Boolean,
    /// RFC 3339 in rows_json; an Iceberg `timestamptz` (microseconds, UTC).
    Timestamp,
}

impl ColumnType {
    /// The contract's type name, or None for anything else.
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "string" => Some(Self::String),
            "long" => Some(Self::Long),
            "int" => Some(Self::Int),
            "boolean" => Some(Self::Boolean),
            "timestamp" => Some(Self::Timestamp),
            _ => None,
        }
    }

    /// The DuckDB type; DuckDB's Iceberg writer maps each one to the
    /// Iceberg type of the same name (TIMESTAMPTZ to `timestamptz`).
    pub fn duckdb_type(self) -> &'static str {
        match self {
            Self::String => "VARCHAR",
            Self::Long => "BIGINT",
            Self::Int => "INTEGER",
            Self::Boolean => "BOOLEAN",
            Self::Timestamp => "TIMESTAMPTZ",
        }
    }

    fn expected(self) -> &'static str {
        match self {
            Self::String => "a JSON string without NUL characters",
            Self::Long => "a JSON integer within 64 bits",
            Self::Int => "a JSON integer within 32 bits",
            Self::Boolean => "a JSON boolean",
            Self::Timestamp => "an RFC 3339 timestamp string",
        }
    }
}

/// One typed value, rendered only through `Cell::sql`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Cell {
    Null,
    Text(String),
    Long(i64),
    Int(i32),
    Bool(bool),
    /// UTC, `YYYY-MM-DD HH:MM:SS.ffffff+00`.
    Timestamp(String),
}

impl Cell {
    fn parse(value: Option<&Value>, kind: ColumnType) -> Option<Self> {
        let value = match value {
            None | Some(Value::Null) => return Some(Self::Null),
            Some(v) => v,
        };
        match (kind, value) {
            (ColumnType::String, Value::String(s)) if !s.contains('\0') => {
                Some(Self::Text(s.clone()))
            }
            (ColumnType::Long, Value::Number(n)) => n.as_i64().map(Self::Long),
            (ColumnType::Int, Value::Number(n)) => n
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .map(Self::Int),
            (ColumnType::Boolean, Value::Bool(b)) => Some(Self::Bool(*b)),
            (ColumnType::Timestamp, Value::String(s)) => DateTime::parse_from_rfc3339(s)
                .ok()
                .map(|t| Self::Timestamp(utc_text(&t.with_timezone(&Utc)))),
            _ => None,
        }
    }

    fn sql(&self, kind: ColumnType) -> String {
        let value = match self {
            Self::Null => "NULL".to_string(),
            Self::Text(s) | Self::Timestamp(s) => literal(s),
            Self::Long(n) => n.to_string(),
            Self::Int(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
        };
        format!("CAST({value} AS {})", kind.duckdb_type())
    }
}

fn utc_text(t: &DateTime<Utc>) -> String {
    t.format("%Y-%m-%d %H:%M:%S%.6f+00").to_string()
}

/// A lowercase plain identifier: `[a-z_][a-z0-9_]*`, at most MAX_NAME long.
fn plain(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    first_ok
        && name.len() <= MAX_NAME
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A name for an error message: itself when plain, otherwise a placeholder
/// (it may be anything, so it is not echoed).
fn shown(name: &str) -> String {
    if plain(name) {
        name.to_string()
    } else {
        "<not a plain name>".to_string()
    }
}

/// A validated batch: the table, its typed columns, the key and the rows,
/// one per key (a later row with the same key replaces an earlier one).
#[derive(Clone, PartialEq, Eq)]
pub struct SystemBatch {
    schema: String,
    table: String,
    columns: Vec<(String, ColumnType)>,
    /// Positions of the key columns in `columns`.
    key: Vec<usize>,
    rows: Vec<Vec<Cell>>,
}

impl std::fmt::Debug for SystemBatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemBatch")
            .field("table", &self.table_name())
            .field("columns", &self.columns)
            .field("rows", &self.rows.len())
            .finish()
    }
}

impl SystemBatch {
    /// Validates the export against the contract (agent.proto SystemExport).
    pub fn parse(spec: &SystemExport) -> Result<Self, SystemExportError> {
        let (schema, table) = parse_table(&spec.table)?;
        let columns = parse_columns(&spec.columns)?;
        let key = parse_key(&columns, &spec.key_columns)?;
        let mut batch = Self {
            schema,
            table,
            columns,
            key,
            rows: Vec::new(),
        };
        batch.rows = batch.parse_rows(&spec.rows_json)?;
        Ok(batch)
    }

    /// `<schema>.<table>`
    pub fn table_name(&self) -> String {
        format!("{}.{}", self.schema, self.table)
    }

    /// Rows merged (one per key).
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// CREATE SCHEMA, CREATE TABLE, one ADD COLUMN per non-key column (all
    /// IF NOT EXISTS) and one MERGE, in this order, each its own commit: the
    /// MERGE is the only data commit, and a replay changes nothing.
    pub fn statements(&self, alias: &str) -> Vec<String> {
        let mut sql = vec![
            format!(
                "CREATE SCHEMA IF NOT EXISTS {}.{}",
                ident(alias),
                ident(&self.schema)
            ),
            self.create_table(alias),
        ];
        sql.extend(self.add_columns(alias));
        sql.push(self.merge(alias));
        sql
    }

    fn quoted(&self, alias: &str) -> String {
        format!(
            "{}.{}.{}",
            ident(alias),
            ident(&self.schema),
            ident(&self.table)
        )
    }

    fn create_table(&self, alias: &str) -> String {
        let columns: Vec<String> = self
            .columns
            .iter()
            .map(|(name, kind)| format!("{} {}", ident(name), kind.duckdb_type()))
            .collect();
        format!(
            "CREATE TABLE IF NOT EXISTS {} ({})",
            self.quoted(alias),
            columns.join(", ")
        )
    }

    /// Adds each non-key column an older table lacks, nullable.
    fn add_columns(&self, alias: &str) -> Vec<String> {
        let table = self.quoted(alias);
        self.columns
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.key.contains(i))
            .map(|(_, (name, kind))| {
                format!(
                    "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {} {}",
                    ident(name),
                    kind.duckdb_type()
                )
            })
            .collect()
    }

    fn values(&self) -> String {
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|row| {
                let cells: Vec<String> = row
                    .iter()
                    .zip(&self.columns)
                    .map(|(cell, (_, kind))| cell.sql(*kind))
                    .collect();
                format!("({})", cells.join(", "))
            })
            .collect();
        rows.join(", ")
    }

    /// Matched rows are updated only when a non-key value differs, so a
    /// replayed batch writes nothing; the others are inserted.
    fn merge(&self, alias: &str) -> String {
        let names: Vec<String> = self.columns.iter().map(|(n, _)| ident(n)).collect();
        let on: Vec<String> = self
            .key
            .iter()
            .map(|&i| format!("target.{0} = src.{0}", names[i]))
            .collect();
        let rest: Vec<&String> = (0..names.len())
            .filter(|i| !self.key.contains(i))
            .map(|i| &names[i])
            .collect();
        let mut sql = format!(
            "MERGE INTO {} AS target USING (VALUES {}) AS src({}) ON {} ",
            self.quoted(alias),
            self.values(),
            names.join(", "),
            on.join(" AND ")
        );
        if !rest.is_empty() {
            let changed: Vec<String> = rest
                .iter()
                .map(|n| format!("target.{n} IS DISTINCT FROM src.{n}"))
                .collect();
            let set: Vec<String> = rest.iter().map(|n| format!("{n} = src.{n}")).collect();
            sql.push_str(&format!(
                "WHEN MATCHED AND ({}) THEN UPDATE SET {} ",
                changed.join(" OR "),
                set.join(", ")
            ));
        }
        let inserted: Vec<String> = names.iter().map(|n| format!("src.{n}")).collect();
        sql.push_str(&format!(
            "WHEN NOT MATCHED THEN INSERT ({}) VALUES ({})",
            names.join(", "),
            inserted.join(", ")
        ));
        sql
    }

    fn parse_rows(&self, rows_json: &str) -> Result<Vec<Vec<Cell>>, SystemExportError> {
        let value: Value =
            serde_json::from_str(rows_json).map_err(|e| SystemExportError::BadJson {
                line: e.line(),
                column: e.column(),
            })?;
        let items = match value {
            Value::Array(items) if !items.is_empty() => items,
            _ => return Err(SystemExportError::NotRows),
        };
        let mut rows: Vec<Vec<Cell>> = Vec::with_capacity(items.len());
        let mut by_key: BTreeMap<Vec<Cell>, usize> = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            let row = self.parse_row(index, item)?;
            let key: Vec<Cell> = self.key.iter().map(|&i| row[i].clone()).collect();
            match by_key.get(&key) {
                Some(&at) => rows[at] = row,
                None => {
                    by_key.insert(key, rows.len());
                    rows.push(row);
                }
            }
        }
        Ok(rows)
    }

    fn parse_row(&self, row: usize, item: &Value) -> Result<Vec<Cell>, SystemExportError> {
        let Value::Object(fields) = item else {
            return Err(SystemExportError::RowNotObject(row));
        };
        if let Some(field) = fields
            .keys()
            .find(|k| !self.columns.iter().any(|(n, _)| n == *k))
        {
            return Err(SystemExportError::UnknownField {
                row,
                field: shown(field),
            });
        }
        let mut cells = Vec::with_capacity(self.columns.len());
        for (i, (name, kind)) in self.columns.iter().enumerate() {
            let cell = Cell::parse(fields.get(name), *kind).ok_or_else(|| {
                SystemExportError::BadValue {
                    row,
                    column: name.clone(),
                    expected: kind.expected(),
                }
            })?;
            if cell == Cell::Null && self.key.contains(&i) {
                return Err(SystemExportError::NullKey {
                    row,
                    column: name.clone(),
                });
            }
            cells.push(cell);
        }
        Ok(cells)
    }
}

fn parse_table(name: &str) -> Result<(String, String), SystemExportError> {
    let parts: Vec<&str> = name.split('.').collect();
    match parts.as_slice() {
        [schema, table] if plain(schema) && plain(table) => {
            Ok(((*schema).to_string(), (*table).to_string()))
        }
        _ => Err(SystemExportError::BadTable(shown_table(name))),
    }
}

fn shown_table(name: &str) -> String {
    let parts: Vec<String> = name.split('.').take(4).map(shown).collect();
    parts.join(".")
}

fn parse_columns(columns: &[SystemColumn]) -> Result<Vec<(String, ColumnType)>, SystemExportError> {
    if columns.is_empty() {
        return Err(SystemExportError::NoColumns);
    }
    let mut typed: Vec<(String, ColumnType)> = Vec::with_capacity(columns.len());
    for column in columns {
        if !plain(&column.name) {
            return Err(SystemExportError::BadColumnName(shown(&column.name)));
        }
        if typed.iter().any(|(n, _)| *n == column.name) {
            return Err(SystemExportError::DuplicateColumn(column.name.clone()));
        }
        let kind =
            ColumnType::parse(&column.column_type).ok_or_else(|| SystemExportError::BadType {
                column: column.name.clone(),
                kind: shown(&column.column_type),
            })?;
        typed.push((column.name.clone(), kind));
    }
    Ok(typed)
}

fn parse_key(
    columns: &[(String, ColumnType)],
    key_columns: &[String],
) -> Result<Vec<usize>, SystemExportError> {
    if key_columns.is_empty() {
        return Err(SystemExportError::NoKey);
    }
    let mut key = Vec::with_capacity(key_columns.len());
    for name in key_columns {
        let at = columns
            .iter()
            .position(|(n, _)| n == name)
            .ok_or_else(|| SystemExportError::UnknownKey(shown(name)))?;
        if key.contains(&at) {
            return Err(SystemExportError::DuplicateKey(name.clone()));
        }
        key.push(at);
    }
    Ok(key)
}
