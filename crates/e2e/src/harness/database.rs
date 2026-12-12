//! The e2e metastore's own Postgres database, `metastore_e2e`, on the dev
//! stack's server. Sharing the dev metastore's database would let the dev
//! agent claim e2e jobs, so the e2e metastore never sees the dev records.
//!
//! The URL is LAKE_DATABASE_URL with the database name swapped, unless
//! LAKE_E2E_DATABASE_URL names one (used as is, never created; the dev
//! database itself is refused). The e2e metastore migrates the database
//! on start; the migrations create the
//! cluster-wide roles they need (lake_app, lake_scheduler) when missing and
//! grant them to the connecting user, so nothing else is set up here.
//!
//! Phase 5: the byoc deployment of the e2e harness keeps its records in
//! `metastore_byoc_e2e` the same way (LAKE_E2E_BYOC_DATABASE_URL overrides).

use super::env::Env;
use anyhow::{Context, Result, anyhow, bail};
use sqlx::{Connection, PgConnection};
use std::future::Future;

/// Name of the e2e metastore database.
pub const NAME: &str = "metastore_e2e";

/// Postgres error code of CREATE DATABASE when the database exists.
const DUPLICATE_DATABASE: &str = "42P04";

/// Name of the byoc deployment's database in the e2e harness (phase 5).
pub const BYOC_NAME: &str = "metastore_byoc_e2e";

/// URL of the e2e metastore database (no value is ever printed).
pub fn url(env: &Env) -> Result<String> {
    named_url(env, NAME, "LAKE_E2E_DATABASE_URL")
}

/// URL of database `name`: `override_var` when set, else LAKE_DATABASE_URL
/// with the database name swapped.
/// Refused when it names the dev database (guard: the console's records).
fn named_url(env: &Env, name: &str, override_var: &str) -> Result<String> {
    let dev = env.get("LAKE_DATABASE_URL")?;
    let url = match env.opt(override_var) {
        Some(url) => url,
        None => with_database(&dev, name)?,
    };
    if database_name(&url) == database_name(&dev) {
        bail!(
            "{override_var} names the dev database (LAKE_DATABASE_URL); the e2e harness never \
             writes into the database the console runs against"
        );
    }
    Ok(url)
}

/// `host:port/database` of a postgres URL (no user info, no query).
fn database_name(url: &str) -> String {
    let base = url.split_once('?').map_or(url, |(base, _)| base);
    let after_scheme = base.split_once("://").map_or(base, |(_, rest)| rest);
    let target = after_scheme
        .rsplit_once('@')
        .map_or(after_scheme, |(_, host)| host);
    target
        .trim_end_matches('/')
        .replace("localhost", "127.0.0.1")
}

/// URL of the byoc deployment's database (not created here).
pub fn byoc_url(env: &Env) -> Result<String> {
    named_url(env, BYOC_NAME, "LAKE_E2E_BYOC_DATABASE_URL")
}

/// The URL of the e2e metastore database, created first when missing.
pub fn ensure(env: &Env) -> Result<String> {
    ensure_named(env, NAME, "LAKE_E2E_DATABASE_URL")
}

/// The URL of the byoc deployment's database (LAKE_E2E_BYOC_DATABASE_URL
/// or `metastore_byoc_e2e`), created first when missing. Never dropped:
/// every run's byoc account lives next to the earlier ones.
pub fn ensure_byoc(env: &Env) -> Result<String> {
    ensure_named(env, BYOC_NAME, "LAKE_E2E_BYOC_DATABASE_URL")
}

fn ensure_named(env: &Env, name: &'static str, override_var: &str) -> Result<String> {
    let url = named_url(env, name, override_var)?;
    if env.opt(override_var).is_some() {
        return Ok(url);
    }
    let dev_url = env.get("LAKE_DATABASE_URL")?;
    run_blocking(move || async move { create_if_missing(&dev_url, name).await })?;
    Ok(url)
}

async fn create_if_missing(dev_url: &str, name: &str) -> Result<()> {
    let mut conn = PgConnection::connect(dev_url)
        .await
        .context("connect to the dev metastore database (LAKE_DATABASE_URL)")?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(name)
            .fetch_one(&mut conn)
            .await?;
    if exists {
        return Ok(());
    }
    let create = format!("CREATE DATABASE {name}");
    match sqlx::raw_sql(&create).execute(&mut conn).await {
        Ok(_) => Ok(()),
        // Another test binary created it in the meantime.
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some(DUPLICATE_DATABASE) => Ok(()),
        Err(e) => Err(e).with_context(|| format!("create database {name}")),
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

    #[test]
    fn the_dev_database_is_recognised_whatever_the_credentials() {
        use super::database_name;
        let dev = database_name("postgres://u:p@127.0.0.1:5442/metastore");
        assert_eq!(
            database_name("postgres://v:q@localhost:5442/metastore?x=1"),
            dev
        );
        assert_ne!(
            database_name("postgres://u:p@127.0.0.1:5442/metastore_e2e"),
            dev
        );
    }
}
