//! The e2e metastore's own Postgres database, `metastore_e2e`, on the dev
//! stack's server. Sharing the dev metastore's database would let the dev
//! agent claim e2e jobs, so the e2e metastore never sees the dev records.
//!
//! The URL is LAKE_DATABASE_URL with the database name swapped, unless
//! LAKE_E2E_DATABASE_URL names one (used as is, never created). The e2e
//! metastore migrates the database on start; the migrations create the
//! cluster-wide roles they need (lake_app, lake_scheduler) when missing and
//! grant them to the connecting user, so nothing else is set up here.

use super::env::Env;
use anyhow::{Context, Result, anyhow};
use sqlx::{Connection, PgConnection};
use std::future::Future;

/// Name of the e2e metastore database.
pub const NAME: &str = "metastore_e2e";

/// Postgres error code of CREATE DATABASE when the database exists.
const DUPLICATE_DATABASE: &str = "42P04";

/// URL of the e2e metastore database (no value is ever printed).
pub fn url(env: &Env) -> Result<String> {
    if let Some(url) = env.opt("LAKE_E2E_DATABASE_URL") {
        return Ok(url);
    }
    with_database(&env.get("LAKE_DATABASE_URL")?, NAME)
}

/// The URL of the e2e metastore database, created first when missing.
pub fn ensure(env: &Env) -> Result<String> {
    let url = url(env)?;
    if env.opt("LAKE_E2E_DATABASE_URL").is_some() {
        return Ok(url);
    }
    let dev_url = env.get("LAKE_DATABASE_URL")?;
    run_blocking(move || async move { create_if_missing(&dev_url).await })?;
    Ok(url)
}

async fn create_if_missing(dev_url: &str) -> Result<()> {
    let mut conn = PgConnection::connect(dev_url)
        .await
        .context("connect to the dev metastore database (LAKE_DATABASE_URL)")?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(NAME)
            .fetch_one(&mut conn)
            .await?;
    if exists {
        return Ok(());
    }
    let create = format!("CREATE DATABASE {NAME}");
    match sqlx::raw_sql(&create).execute(&mut conn).await {
        Ok(_) => Ok(()),
        // Another test binary created it in the meantime.
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some(DUPLICATE_DATABASE) => Ok(()),
        Err(e) => Err(e).with_context(|| format!("create database {NAME}")),
    }
}

/// `url` with its database name replaced by `database`; the query string is kept.
fn with_database(url: &str, database: &str) -> Result<String> {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let scheme_end = base
        .find("://")
        .map(|i| i + 3)
        .ok_or_else(|| anyhow!("LAKE_DATABASE_URL is not a postgres:// URL"))?;
    // The path starts at the first '/' after the user info, if any.
    let host_start = base[scheme_end..]
        .rfind('@')
        .map_or(scheme_end, |i| scheme_end + i + 1);
    let path_start = base[host_start..]
        .find('/')
        .map_or(base.len(), |i| host_start + i);
    let mut swapped = format!("{}/{database}", &base[..path_start]);
    if let Some(query) = query {
        swapped.push('?');
        swapped.push_str(query);
    }
    Ok(swapped)
}

/// Runs async work to completion from sync code, also inside a test's
/// runtime: on its own thread with its own runtime.
pub(crate) fn run_blocking<T, F, Fut>(make: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T>>,
{
    let worker = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(make())
    });
    worker
        .join()
        .map_err(|_| anyhow!("blocking harness work panicked"))?
}

#[cfg(test)]
mod tests {
    use super::with_database;

    #[test]
    fn the_database_name_is_swapped_and_the_rest_kept() {
        let cases = [
            ("postgres://u:p@h:5442/metastore", "postgres://u:p@h:5442/x"),
            (
                "postgres://u:p@h:5442/metastore?sslmode=disable",
                "postgres://u:p@h:5442/x?sslmode=disable",
            ),
            (
                "postgres://u:p/q@h:5442/metastore",
                "postgres://u:p/q@h:5442/x",
            ),
            ("postgres://h:5442", "postgres://h:5442/x"),
        ];
        for (url, swapped) in cases {
            assert_eq!(with_database(url, "x").unwrap(), swapped);
        }
        assert!(with_database("metastore", "x").is_err());
    }
}
