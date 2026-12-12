//! Proof that data-plane content never reached a control-plane database
//! (AC-AI-02, AC-AI-03, AC-INS-01, secrets): every row of every table of
//! the database, as text, is searched for a marker string.
//!
//! The search runs with `row_security = off`, so a row-level policy that
//! would hide rows from the connecting role makes the query fail instead of
//! silently passing. Only table names are reported, never row contents.

use anyhow::{Context, Result};
use sqlx::{Connection, PgConnection, Row};

/// The tables of the database at `url` with a row whose text holds `needle`.
pub async fn tables_mentioning(url: &str, needle: &str) -> Result<Vec<String>> {
    let mut conn = PgConnection::connect(url)
        .await
        .context("connect to a control-plane database")?;
    sqlx::raw_sql("SET row_security = off")
        .execute(&mut conn)
        .await?;
    let tables = sqlx::query(
        "SELECT quote_ident(table_schema) || '.' || quote_ident(table_name) AS t \
         FROM information_schema.tables \
         WHERE table_type = 'BASE TABLE' \
           AND table_schema NOT IN ('pg_catalog', 'information_schema')",
    )
    .fetch_all(&mut conn)
    .await?;
    let pattern = format!("%{}%", needle.replace('%', "\\%").replace('_', "\\_"));
    let mut hits = Vec::new();
    for row in tables {
        let table: String = row.try_get("t")?;
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} r WHERE r::text LIKE $1)");
        let found: bool = sqlx::query_scalar(&sql)
            .bind(&pattern)
            .fetch_one(&mut conn)
            .await
            .with_context(|| format!("search {table}"))?;
        if found {
            hits.push(table);
        }
    }
    Ok(hits)
}

/// Fails when any of `urls` mentions `needle`, naming `what` it is.
pub async fn ensure_absent(urls: &[String], needle: &str, what: &str) -> Result<()> {
    for url in urls {
        let hits = tables_mentioning(url, needle).await?;
        anyhow::ensure!(
            hits.is_empty(),
            "{what} reached the control plane: tables {hits:?}"
        );
    }
    Ok(())
}

/// Sanity check of the search itself: `needle` is found where it was put.
pub async fn ensure_present(url: &str, needle: &str) -> Result<()> {
    let hits = tables_mentioning(url, needle).await?;
    anyhow::ensure!(!hits.is_empty(), "the search does not see {needle:?}");
    Ok(())
}
