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
//! ADR-036 default (`service_env`): when the dev cluster's service roles can
//! log in (dev/db-roles.sh) and their passwords are set (LAKE_PG_*_PASSWORD),
//! the e2e metastores log in as them, like dev/up.sh's, and migrate through
//! lake_migrator; a database made here is then owned by lake_owner.
//! Otherwise they get the superuser URL (the fallback).
//!
//! Phase 5: the byoc deployment of the e2e harness keeps its records in
//! `metastore_byoc_e2e` the same way (LAKE_E2E_BYOC_DATABASE_URL overrides).

use super::env::Env;
use anyhow::{Context, Result, anyhow, bail};
use sqlx::{Connection, PgConnection};
use std::future::Future;
use std::sync::OnceLock;

/// The service logins (role, password setting) and the metastore setting
/// each one's URL goes to.
const LOGINS: [(&str, &str, &str); 4] = [
    ("lake_app", "LAKE_PG_APP_PASSWORD", "LAKE_DATABASE_URL_APP"),
    (
        "lake_scheduler",
        "LAKE_PG_SCHEDULER_PASSWORD",
        "LAKE_DATABASE_URL_SCHEDULER",
    ),
    (
        "lake_platform",
        "LAKE_PG_PLATFORM_PASSWORD",
        "LAKE_DATABASE_URL_PLATFORM",
    ),
    (
        "lake_migrator",
        "LAKE_PG_MIGRATOR_PASSWORD",
        "LAKE_MIGRATE_DATABASE_URL",
    ),
];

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

/// The database settings of a metastore on the database at `url`: its
/// service logins when they are usable, else the superuser URL. Every name
/// is set (empty when unused), so a value inherited from the test process's
/// environment never reaches the metastore.
pub fn service_env(env: &Env, url: &str) -> Result<Vec<(&'static str, String)>> {
    let mut vars = Vec::new();
    if logins_usable(env)? {
        vars.push(("LAKE_DATABASE_URL", String::new()));
        for (role, password, var) in LOGINS {
            vars.push((var, with_login(url, role, &env.get(password)?)?));
        }
        vars.push(("LAKE_DEV_AUTO_MIGRATE", "1".to_string()));
    } else {
        vars.push(("LAKE_DATABASE_URL", url.to_string()));
        for (_, _, var) in LOGINS {
            vars.push((var, String::new()));
        }
        vars.push(("LAKE_DEV_AUTO_MIGRATE", String::new()));
    }
    Ok(vars)
}

/// True when every service password is set and every service role can log
/// in (asked once per test binary, as the dev superuser).
fn logins_usable(env: &Env) -> Result<bool> {
    static USABLE: OnceLock<bool> = OnceLock::new();
    if let Some(usable) = USABLE.get() {
        return Ok(*usable);
    }
    if LOGINS
        .iter()
        .any(|(_, password, _)| env.opt(password).is_none())
    {
        return Ok(*USABLE.get_or_init(|| false));
    }
    let dev_url = env.get("LAKE_DATABASE_URL")?;
    let roles: Vec<String> = LOGINS.iter().map(|(r, _, _)| r.to_string()).collect();
    let usable = run_blocking(move || async move {
        let mut conn = PgConnection::connect(&dev_url)
            .await
            .context("connect to the dev metastore database (LAKE_DATABASE_URL)")?;
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_roles WHERE rolname = ANY($1) AND rolcanlogin \
               AND NOT rolsuper AND NOT rolbypassrls",
        )
        .bind(&roles)
        .fetch_one(&mut conn)
        .await?;
        Ok(n == roles.len() as i64)
    })?;
    Ok(*USABLE.get_or_init(|| usable))
}

/// `url` logging in as `user` with `password` (percent-encoded).
fn with_login(url: &str, user: &str, password: &str) -> Result<String> {
    let scheme_end = url
        .find("://")
        .map(|i| i + 3)
        .ok_or_else(|| anyhow!("LAKE_DATABASE_URL is not a postgres:// URL"))?;
    // As `with_database`: the user info ends at the last '@' before the query.
    let base_end = url.find('?').unwrap_or(url.len());
    let host_start = url[scheme_end..base_end]
        .rfind('@')
        .map_or(scheme_end, |i| scheme_end + i + 1);
    let host = &url[host_start..];
    let encoded: String = password
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    Ok(format!("{}{user}:{encoded}@{host}", &url[..scheme_end]))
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
    // Owned by lake_owner once the roles exist (migration 0029), so
    // lake_migrator can migrate it.
    let owner: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_owner')")
            .fetch_one(&mut conn)
            .await?;
    let create = if owner {
        format!("CREATE DATABASE {name} OWNER lake_owner")
    } else {
        format!("CREATE DATABASE {name}")
    };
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
    fn a_service_login_replaces_the_credentials_only() {
        use super::with_login;
        assert_eq!(
            with_login(
                "postgres://lake:x@h:5442/metastore_e2e?a=b",
                "lake_app",
                "p@ss/w"
            )
            .unwrap(),
            "postgres://lake_app:p%40ss%2Fw@h:5442/metastore_e2e?a=b"
        );
        assert_eq!(
            with_login("postgres://h:5442/m", "lake_app", "p").unwrap(),
            "postgres://lake_app:p@h:5442/m"
        );
        assert_eq!(
            with_login("postgres://u:p/q@h:5442/m", "lake_app", "p").unwrap(),
            "postgres://lake_app:p@h:5442/m"
        );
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
