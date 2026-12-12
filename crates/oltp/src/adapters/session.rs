//! One connection inside one database: synced-table loads and the change
//! feed's slot, all over the wire protocol (COPY, SQL functions of core
//! logical decoding; no extension).

use async_trait::async_trait;
use sqlx::{Connection, Executor, PgConnection, Row};
use tokio::io::AsyncReadExt;

use super::{pg_error, sqlstate};
use crate::domain::{Lsn, PgColumn, PgTable, quote_ident, quote_literal};
use crate::ports::{FeedSource, OltpError, OltpSession, SourceRow, TableLoad};

/// The backfill cursor; one per session at a time.
const CURSOR: &str = "noddle_backfill";

pub(super) struct PgSession {
    conn: PgConnection,
}

impl PgSession {
    pub(super) fn new(conn: PgConnection) -> Self {
        PgSession { conn }
    }
}

fn column_list(columns: &[PgColumn]) -> String {
    let mut parts = Vec::with_capacity(columns.len());
    for column in columns {
        parts.push(format!("{} {}", quote_ident(&column.name), column.pg_type));
    }
    parts.join(", ")
}

/// `"schema"."noddle_staging_<suffix>"`: in the target's schema, so the
/// rename at the end stays inside it.
fn staging_name(load: &TableLoad) -> String {
    let suffix: String = load
        .staging_suffix
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect();
    format!(
        "{}.{}",
        quote_ident(&load.target.schema),
        quote_ident(&format!("noddle_staging_{suffix}").to_ascii_lowercase())
    )
}

async fn exec(conn: &mut PgConnection, sql: &str, step: &'static str) -> Result<(), OltpError> {
    // A query string with no arguments goes as a simple query, so it may
    // hold several statements.
    conn.execute(sql).await.map(drop).map_err(pg_error(step))
}

/// Stream the CSV file into `COPY ... FROM STDIN`; returns the rows copied.
async fn copy_file(
    conn: &mut PgConnection,
    table: &str,
    path: &std::path::Path,
) -> Result<u64, OltpError> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| OltpError::Refused("the exported snapshot file is missing".into()))?;
    let statement = format!("COPY {table} FROM STDIN (FORMAT csv, NULL '\\N')");
    let mut copy = conn
        .copy_in_raw(&statement)
        .await
        .map_err(pg_error("start COPY"))?;
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = match file.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                let _ = copy.abort("read failed").await;
                return Err(OltpError::Refused(
                    "reading the exported snapshot failed".into(),
                ));
            }
        };
        copy.send(buffer[..read].to_vec())
            .await
            .map_err(pg_error("COPY data"))?;
    }
    copy.finish().await.map_err(pg_error("finish COPY"))
}

/// `SELECT "a"::text, ... FROM table`: every value as Postgres prints it, the
/// same text pgoutput sends, so backfilled and fed rows cast alike.
fn snapshot_select(table: &PgTable, columns: &[String]) -> String {
    let cells: Vec<String> = columns
        .iter()
        .map(|c| format!("{}::text", quote_ident(c)))
        .collect();
    format!("SELECT {} FROM {}", cells.join(", "), table.quoted())
}

fn text_row(row: &sqlx::postgres::PgRow) -> Result<SourceRow, OltpError> {
    let mut cells = Vec::with_capacity(row.len());
    for i in 0..row.len() {
        let cell: Option<String> = row
            .try_get(i)
            .map_err(|_| OltpError::Refused("a backfill row is not text".into()))?;
        cells.push(cell);
    }
    Ok(cells)
}

impl PgSession {
    async fn source_columns(&mut self, table: &PgTable) -> Result<Vec<String>, OltpError> {
        let columns: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute WHERE attrelid = to_regclass($1) \
             AND attnum > 0 AND NOT attisdropped ORDER BY attnum",
        )
        .bind(table.quoted())
        .fetch_all(&mut self.conn)
        .await
        .map_err(pg_error("read the source columns"))?;
        if columns.is_empty() {
            return Err(OltpError::Refused(format!(
                "source table {table} does not exist"
            )));
        }
        Ok(columns)
    }

    async fn has_primary_key(&mut self, feed: &FeedSource) -> Result<bool, OltpError> {
        let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(feed.table.quoted())
            .fetch_one(&mut self.conn)
            .await
            .map_err(pg_error("look up the source table"))?;
        if !exists {
            return Err(OltpError::Refused(format!(
                "source table {} does not exist",
                feed.table
            )));
        }
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_index WHERE indrelid = to_regclass($1) AND indisprimary)",
        )
        .bind(feed.table.quoted())
        .fetch_one(&mut self.conn)
        .await
        .map_err(pg_error("look up the primary key"))
    }

    async fn ensure_publication(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        let found: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM pg_publication WHERE pubname = $1")
                .bind(&feed.slot)
                .fetch_optional(&mut self.conn)
                .await
                .map_err(pg_error("look up the publication"))?;
        if found.is_some() {
            return Ok(());
        }
        let create = format!(
            "CREATE PUBLICATION {} FOR TABLE {}",
            quote_ident(&feed.slot),
            feed.table.quoted()
        );
        match self.conn.execute(create.as_str()).await {
            Err(e) if sqlstate(&e).as_deref() == Some("42710") => Ok(()),
            other => other.map(drop).map_err(pg_error("create the publication")),
        }
    }

    /// Replication slots are server-wide while each instance (and so each
    /// account) has its own database: a slot of this name in another
    /// database is never used, advanced or dropped from here.
    async fn ensure_slot(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        let here: Option<bool> = sqlx::query_scalar(
            "SELECT database IS NOT DISTINCT FROM current_database() \
             FROM pg_replication_slots WHERE slot_name = $1",
        )
        .bind(&feed.slot)
        .fetch_optional(&mut self.conn)
        .await
        .map_err(pg_error("look up the replication slot"))?;
        match here {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(OltpError::Refused(format!(
                    "replication slot {} belongs to another database",
                    feed.slot
                )));
            }
            None => {}
        }
        let created = sqlx::query("SELECT pg_create_logical_replication_slot($1, 'pgoutput')")
            .bind(&feed.slot)
            .execute(&mut self.conn)
            .await;
        match created {
            Err(e) if sqlstate(&e).as_deref() == Some("42710") => Ok(()),
            other => other
                .map(drop)
                .map_err(pg_error("create the replication slot")),
        }
    }
}

#[async_trait]
impl OltpSession for PgSession {
    async fn replace_table(&mut self, load: &TableLoad) -> Result<u64, OltpError> {
        let staging = staging_name(load);
        let target = load.target.quoted();
        let mut tx = self.conn.begin().await.map_err(pg_error("begin"))?;
        let schema = format!(
            "CREATE SCHEMA IF NOT EXISTS {}",
            quote_ident(&load.target.schema)
        );
        exec(&mut tx, &schema, "create the schema").await?;
        let create = format!(
            "DROP TABLE IF EXISTS {staging}; CREATE TABLE {staging} ({})",
            column_list(&load.columns)
        );
        exec(&mut tx, &create, "create the staging table").await?;
        let rows = copy_file(&mut tx, &staging, &load.csv_path).await?;
        let name = quote_ident(&load.target.table);
        let swap = format!(
            "DROP TABLE IF EXISTS {target}; ALTER TABLE {staging} RENAME TO {name}; COMMENT ON TABLE {target} IS {}",
            quote_literal(&load.comment)
        );
        exec(&mut tx, &swap, "swap the synced table in").await?;
        tx.commit().await.map_err(pg_error("commit"))?;
        Ok(rows)
    }

    async fn ensure_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        if !self.has_primary_key(feed).await? {
            return Err(OltpError::Refused(format!(
                "source table {} has no primary key",
                feed.table
            )));
        }
        // The publication must exist before the slot starts decoding.
        self.ensure_publication(feed).await?;
        self.ensure_slot(feed).await
    }

    async fn peek_changes(
        &mut self,
        feed: &FeedSource,
        max_changes: u32,
    ) -> Result<Vec<Vec<u8>>, OltpError> {
        let limit = i32::try_from(max_changes).unwrap_or(i32::MAX);
        sqlx::query_scalar(
            "SELECT data FROM pg_logical_slot_peek_binary_changes($1, NULL, $2, \
             'proto_version', '1', 'publication_names', $3)",
        )
        .bind(&feed.slot)
        .bind(limit)
        .bind(&feed.slot)
        .fetch_all(&mut self.conn)
        .await
        .map_err(pg_error("read the replication slot"))
    }

    async fn advance_slot(&mut self, feed: &FeedSource, upto: Lsn) -> Result<(), OltpError> {
        sqlx::query("SELECT pg_replication_slot_advance($1, $2::pg_lsn)")
            .bind(&feed.slot)
            .bind(upto.to_string())
            .execute(&mut self.conn)
            .await
            .map(drop)
            .map_err(pg_error("advance the replication slot"))
    }

    async fn lock_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        // Session-level: released when the connection closes, also on a crash.
        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtext($1))")
            .bind(format!("noddle.change-feed:{}", feed.slot))
            .fetch_one(&mut self.conn)
            .await
            .map_err(pg_error("lock the change feed"))?;
        if locked {
            Ok(())
        } else {
            Err(OltpError::Unavailable(
                "another run of this change feed is in progress".into(),
            ))
        }
    }

    async fn open_snapshot(&mut self, table: &PgTable) -> Result<Vec<String>, OltpError> {
        exec(
            &mut self.conn,
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
            "begin the snapshot",
        )
        .await?;
        // The first statement of the transaction fixes its snapshot.
        let columns = self.source_columns(table).await?;
        let declare = format!(
            "DECLARE {CURSOR} NO SCROLL CURSOR FOR {}",
            snapshot_select(table, &columns)
        );
        exec(&mut self.conn, &declare, "open the snapshot cursor").await?;
        Ok(columns)
    }

    async fn fetch_snapshot(&mut self, max_rows: u32) -> Result<Vec<SourceRow>, OltpError> {
        let fetch = format!("FETCH FORWARD {} FROM {CURSOR}", max_rows.max(1));
        // No arguments: a simple query, rows in text format.
        let rows = self
            .conn
            .fetch_all(fetch.as_str())
            .await
            .map_err(pg_error("read the snapshot"))?;
        rows.iter().map(text_row).collect()
    }

    async fn close_snapshot(&mut self) -> Result<(), OltpError> {
        exec(&mut self.conn, "COMMIT", "end the snapshot").await
    }

    async fn drop_feed(&mut self, feed: &FeedSource) -> Result<(), OltpError> {
        self.lock_feed(feed).await?;
        sqlx::query(
            "SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots \
             WHERE slot_name = $1 AND database = current_database()",
        )
        .bind(&feed.slot)
        .execute(&mut self.conn)
        .await
        .map_err(pg_error("drop the replication slot"))?;
        let drop = format!("DROP PUBLICATION IF EXISTS {}", quote_ident(&feed.slot));
        exec(&mut self.conn, &drop, "drop the publication").await
    }

    async fn drop_table(&mut self, table: &PgTable) -> Result<(), OltpError> {
        let drop = format!("DROP TABLE IF EXISTS {}", table.quoted());
        exec(&mut self.conn, &drop, "drop the synced table").await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::PgTable;

    #[test]
    fn staging_stays_in_the_target_schema() {
        let load = TableLoad {
            target: PgTable::parse("app.orders").unwrap(),
            columns: vec![],
            csv_path: "/tmp/x.csv".into(),
            comment: String::new(),
            staging_suffix: "6F1C-77;drop".into(),
        };
        assert_eq!(staging_name(&load), "\"app\".\"noddle_staging_6f1c77drop\"");
        let cols = [PgColumn {
            name: "a\"b".into(),
            pg_type: "integer".into(),
        }];
        assert_eq!(column_list(&cols), "\"a\"\"b\" integer");
    }

    // covers("AC-OLTP-04")
    #[test]
    fn the_snapshot_reads_every_column_as_text() {
        let table = PgTable::parse("app.orders").unwrap();
        let sql = snapshot_select(&table, &["id".into(), "v\"x".into()]);
        assert_eq!(
            sql,
            "SELECT \"id\"::text, \"v\"\"x\"::text FROM \"app\".\"orders\""
        );
    }
}
