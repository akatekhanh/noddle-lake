//! The DuckDB side of a stream_ingest run: the bronze table's DDL, the
//! statements that read the table's offsets, and the append.
//!
//! The append is one transaction (one Iceberg commit): INSERTs of the
//! fetched records plus the per-partition `noddle.stream.next.*`
//! properties. Each INSERT keeps only records past the last offset the
//! table holds for their partition, so a transaction the worker replays
//! after a commit conflict - or a run racing another run of the same
//! table - never appends a record twice. Rows travel as SQL over the
//! worker's stdin: the worker's lockdown reads no local files.

use std::collections::BTreeMap;

use super::{Format, PartitionKey, StreamRecord};
use crate::domain::feed::{LakeTable, ident, literal};

/// business-spec streaming.bronze_columns, in order.
pub const BRONZE_COLUMNS: [&str; 6] = [
    "_topic",
    "_partition",
    "_offset",
    "_timestamp",
    "_key",
    "value",
];

/// Table property prefix of a partition's next offset.
pub const NEXT_PROPERTY: &str = "noddle.stream.next.";

/// Describe rows that carry a partition's largest `_offset` in the table.
const ROW_OFFSET: &str = "row-offset:";

/// Records per INSERT statement.
const ROWS_PER_INSERT: usize = 500;
/// Bytes of key and value per INSERT statement (soft: one record more).
const BYTES_PER_INSERT: u64 = 4 * 1024 * 1024;

/// DuckDB types of the bronze columns for a format.
pub fn column_types(format: Format) -> [&'static str; 6] {
    let bytes = match format {
        Format::Raw => "BLOB",
        Format::Json => "VARCHAR",
    };
    ["VARCHAR", "INTEGER", "BIGINT", "TIMESTAMPTZ", bytes, bytes]
}

/// How DESCRIBE may spell each type.
fn same_type(described: &str, wanted: &str) -> bool {
    let d = described.to_ascii_uppercase();
    d == wanted || (wanted == "TIMESTAMPTZ" && d == "TIMESTAMP WITH TIME ZONE")
}

fn quoted(alias: &str, t: &LakeTable) -> String {
    format!("{}.{}.{}", ident(alias), ident(&t.schema), ident(&t.table))
}

/// CREATE TABLE IF NOT EXISTS with the bronze columns.
pub fn create_statement(alias: &str, t: &LakeTable, format: Format) -> String {
    let columns: Vec<String> = BRONZE_COLUMNS
        .iter()
        .zip(column_types(format))
        .map(|(c, ty)| format!("{} {ty}", ident(c)))
        .collect();
    format!(
        "CREATE TABLE IF NOT EXISTS {} ({})",
        quoted(alias, t),
        columns.join(", ")
    )
}

/// Worker statements whose rows the agent reads back (as `describe`):
/// 0 = the table's columns, 1 = key/value rows - the `noddle.stream.*`
/// properties and each partition's largest `_offset`. Never row values.
pub fn describe_statements(alias: &str, t: &LakeTable) -> Vec<String> {
    let table = quoted(alias, t);
    let dotted = format!("{alias}.{}.{}", t.schema, t.table);
    vec![
        format!("DESCRIBE SELECT * FROM {table}"),
        format!(
            "SELECT key, value FROM iceberg_table_properties({}) WHERE key LIKE 'noddle.stream.%' \
             UNION ALL SELECT '{ROW_OFFSET}' || \"_topic\" || ':' || CAST(\"_partition\" AS VARCHAR) AS key, \
             CAST(max(\"_offset\") AS VARCHAR) AS value FROM {table} GROUP BY \"_topic\", \"_partition\"",
            literal(&dotted)
        ),
    ]
}

/// Whether a described table has the bronze columns of `format`.
pub fn check_columns(columns: &[(String, String)], format: Format) -> Result<(), String> {
    for (name, wanted) in BRONZE_COLUMNS.iter().zip(column_types(format)) {
        match columns.iter().find(|(n, _)| n == name) {
            Some((_, ty)) if same_type(ty, wanted) => {}
            Some((_, ty)) => {
                return Err(format!(
                    "the target table's column {name} is {ty}, not {wanted}; is the format right?"
                ));
            }
            None => return Err(format!("the target table has no bronze column {name}")),
        }
    }
    Ok(())
}

/// The next offset of each partition the table holds: one past its
/// largest `_offset`, or its `noddle.stream.next.*` property if larger.
pub fn cursors(properties: &BTreeMap<String, String>) -> BTreeMap<PartitionKey, i64> {
    let mut out: BTreeMap<PartitionKey, i64> = BTreeMap::new();
    for (key, value) in properties {
        let Ok(n) = value.trim().parse::<i64>() else {
            continue;
        };
        let parsed = if let Some(rest) = key.strip_prefix(ROW_OFFSET) {
            rest.rsplit_once(':')
                .map(|(t, p)| (t, p, n.saturating_add(1)))
        } else if let Some(rest) = key.strip_prefix(NEXT_PROPERTY) {
            rest.rsplit_once('.').map(|(t, p)| (t, p, n))
        } else {
            None
        };
        let Some((topic, partition, next)) = parsed else {
            continue;
        };
        let Ok(partition) = partition.parse::<i32>() else {
            continue;
        };
        let slot = out
            .entry(PartitionKey::new(topic, partition))
            .or_insert(next);
        *slot = (*slot).max(next);
    }
    out
}

/// A byte string as text (json format): invalid UTF-8 and NUL become
/// U+FFFD, so a bad message cannot stop the stream.
fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\0', "\u{FFFD}")
}

fn bytes_literal(bytes: Option<&Vec<u8>>, format: Format) -> String {
    match (bytes, format) {
        (None, _) => "NULL".to_string(),
        (Some(b), Format::Json) => literal(&text_of(b)),
        (Some(b), Format::Raw) => format!("from_hex('{}')", hex::encode(b)),
    }
}

fn timestamp_literal(ms: i64) -> String {
    match chrono::DateTime::from_timestamp_millis(ms).filter(|_| ms >= 0) {
        Some(t) => literal(&t.format("%Y-%m-%d %H:%M:%S%.6f+00").to_string()),
        None => "NULL".to_string(),
    }
}

fn row(key: &PartitionKey, r: &StreamRecord, format: Format) -> String {
    format!(
        "({}, {}, {}, {}, {}, {})",
        literal(&key.topic),
        key.partition,
        r.offset,
        timestamp_literal(r.timestamp_ms),
        bytes_literal(r.key.as_ref(), format),
        bytes_literal(r.value.as_ref(), format)
    )
}

/// One INSERT of `rows`, keeping only records past the table's last
/// offset of their partition.
fn insert(alias: &str, t: &LakeTable, format: Format, rows: &[String]) -> String {
    let table = quoted(alias, t);
    let names: Vec<String> = BRONZE_COLUMNS.iter().map(|c| ident(c)).collect();
    let casts: Vec<String> = BRONZE_COLUMNS
        .iter()
        .zip(column_types(format))
        .map(|(c, ty)| format!("CAST(v.{} AS {ty})", ident(c)))
        .collect();
    format!(
        "INSERT INTO {table} ({names}) SELECT {casts} FROM (VALUES {rows}) AS v({names}) \
         WHERE NOT EXISTS (SELECT 1 FROM {table} AS t WHERE t.\"_topic\" = v.\"_topic\" \
         AND t.\"_partition\" = v.\"_partition\" AND t.\"_offset\" >= v.\"_offset\")",
        names = names.join(", "),
        casts = casts.join(", "),
        rows = rows.join(", "),
    )
}

/// The statements of one append, for one transaction: INSERTs of every
/// record (partition by partition, offsets ascending) and the next-offset
/// property of each partition in `next`.
pub fn append_statements(
    alias: &str,
    t: &LakeTable,
    format: Format,
    batches: &BTreeMap<PartitionKey, Vec<StreamRecord>>,
    next: &BTreeMap<PartitionKey, i64>,
) -> Vec<String> {
    let mut statements = Vec::new();
    let (mut rows, mut bytes) = (Vec::new(), 0u64);
    for (key, records) in batches {
        for r in records {
            rows.push(row(key, r, format));
            bytes += r.bytes();
            if rows.len() >= ROWS_PER_INSERT || bytes >= BYTES_PER_INSERT {
                statements.push(insert(alias, t, format, &rows));
                rows.clear();
                bytes = 0;
            }
        }
    }
    if !rows.is_empty() {
        statements.push(insert(alias, t, format, &rows));
    }
    if !next.is_empty() {
        let pairs: Vec<String> = next
            .iter()
            .map(|(k, n)| {
                let name = format!("{NEXT_PROPERTY}{}.{}", k.topic, k.partition);
                format!("{}: {}", literal(&name), literal(&n.to_string()))
            })
            .collect();
        statements.push(format!(
            "SELECT * FROM set_iceberg_table_properties({}, {{{}}})",
            literal(&format!("{alias}.{}.{}", t.schema, t.table)),
            pairs.join(", ")
        ));
    }
    statements
}
