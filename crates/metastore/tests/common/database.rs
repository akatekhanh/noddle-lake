//! The integration tests' own Postgres database, `metastore_test`, on the
//! dev stack's server: test servers never write into the dev database that
//! `dev/up.sh` runs the console against (LAKE_DATABASE_URL).
//!
//! The URL is LAKE_TEST_DATABASE_URL when set, else LAKE_DATABASE_URL with
//! the database name swapped. The database is created once per test binary
//! when missing; every test server migrates it on start (the migrations
//! create the cluster-wide roles they need), so nothing else is set up.
//! A URL naming the dev database is refused (guard). No URL is ever printed.

use std::str::FromStr;
use std::sync::OnceLock;

use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, PgConnection};

/// Name of the integration tests' database.
pub const NAME: &str = "metastore_test";

/// CREATE DATABASE when the database exists.
const DUPLICATE_DATABASE: &str = "42P04";
/// CREATE DATABASE racing another test binary's (pg_database_datname_index).
const UNIQUE_VIOLATION: &str = "23505";

/// The test database URL: `explicit` (LAKE_TEST_DATABASE_URL) or `dev_url`
/// with its database swapped. Panics when it names the dev database.
pub fn url(dev_url: &str, explicit: Option<String>) -> String {
    let url = explicit
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| with_database(dev_url, NAME));
    assert!(
        !same_database(&url, dev_url),
        "refusing to start: the integration tests' database (LAKE_TEST_DATABASE_URL, default \
         {NAME}) is the dev database (LAKE_DATABASE_URL) the console runs against"
    );
    url
}

/// Creates the database at `url` when missing (once per test binary).
pub fn ensure(url: &str) {
    static READY: OnceLock<()> = OnceLock::new();
    READY.get_or_init(|| {
        let url = url.to_string();
        // Own thread and runtime: callers may sit inside a test's runtime.
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(create_if_missing(&url))
        })
        .join()
        .expect("creating the test database panicked");
    });
}

async fn create_if_missing(url: &str) {
    let opts =
        PgConnectOptions::from_str(url).expect("LAKE_TEST_DATABASE_URL is not a postgres URL");
    let name = opts.get_database().unwrap_or(NAME).to_string();
    let mut conn = PgConnection::connect_with(&opts.clone().database("postgres"))
        .await
        .expect("connect to the dev stack's Postgres (is dev/compose.yaml up?)");
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
            .bind(&name)
            .fetch_one(&mut conn)
            .await
            .expect("look up the test database");
    if exists {
        return;
    }
    let create = format!("CREATE DATABASE \"{}\"", name.replace('"', "\"\""));
    match sqlx::raw_sql(&create).execute(&mut conn).await {
        Ok(_) => {}
        Err(sqlx::Error::Database(e))
            if matches!(
                e.code().as_deref(),
                Some(DUPLICATE_DATABASE | UNIQUE_VIOLATION)
            ) => {}
        Err(e) => panic!("create database {name}: {e}"),
    }
}

/// True when both URLs name the same database on the same port (hosts are
/// not compared: localhost and 127.0.0.1 are the same dev server).
fn same_database(a: &str, b: &str) -> bool {
    match (PgConnectOptions::from_str(a), PgConnectOptions::from_str(b)) {
        (Ok(a), Ok(b)) => a.get_port() == b.get_port() && a.get_database() == b.get_database(),
        // Unparsable: compare the text, never let an equal URL through.
        _ => a == b,
    }
}

/// `url` with its database name replaced by `database`; the query string is kept.
fn with_database(url: &str, database: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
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
    swapped
}
