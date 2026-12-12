//! DatabaseAdmin against the dev OLTP Postgres (LAKE_OLTP_*; skipped when
//! unset). Works only on a fresh database and role it creates, and drops
//! both at the end.

#![cfg(test)]

use std::time::{SystemTime, UNIX_EPOCH};

use lake_oltp::adapters::{ServerConfig, StaticServer};
use lake_oltp::ports::{DatabaseAdmin, Login, OltpProvider};
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, Executor, PgConnection};

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn nonce() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}", nanos & 0xffff_ffff_ffff)
}

async fn admin_on(cfg: &ServerConfig, database: &str) -> PgConnection {
    let (host, port) = cfg.endpoint();
    let base: PgConnectOptions = match env("LAKE_OLTP_URL").filter(|u| !u.is_empty()) {
        Some(url) => url.parse().unwrap(),
        None => PgConnectOptions::new()
            .host(&host)
            .port(port)
            .username(&env("LAKE_OLTP_USER").unwrap_or_else(|| "lake_oltp_admin".into()))
            .password(&env("LAKE_OLTP_PASSWORD").unwrap_or_default()),
    };
    PgConnection::connect_with(&base.database(database))
        .await
        .unwrap()
}

fn login_options(cfg: &ServerConfig, database: &str, login: &Login) -> PgConnectOptions {
    let (host, port) = cfg.endpoint();
    PgConnectOptions::new()
        .host(&host)
        .port(port)
        .username(&login.role)
        .password(&login.password)
        .database(database)
}

fn read_only_login(n: &str, database: &str) -> Login {
    let in_ten_minutes = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    Login {
        database: database.to_string(),
        role: format!("nl_p8test_{n}"),
        password: format!("pw-{n}-x"),
        valid_until: i64::try_from(in_ten_minutes).unwrap(),
        write: false,
        database_connection_limit: 25,
        role_prefix: "nl_p8test_".into(),
    }
}

/// A read-only login reads and cannot write; a stop ends its session and
/// refuses it; a start lets it in again.
async fn login_stop_and_start(server: &StaticServer, cfg: &ServerConfig, login: &Login) {
    let database = login.database.as_str();
    server.issue_login(login).await.unwrap();
    let options = login_options(cfg, database, login);
    let mut reader = PgConnection::connect_with(&options).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM public.items")
        .fetch_one(&mut reader)
        .await
        .unwrap();
    assert_eq!(count, 2);
    let insert = reader
        .execute("INSERT INTO public.items VALUES (3, 'x')")
        .await;
    assert!(insert.is_err(), "read only");
    let ended = server.set_connections(database, false).await.unwrap();
    assert!(ended >= 1, "the reader's session ends");
    assert!(PgConnection::connect_with(&options).await.is_err());
    server.set_connections(database, true).await.unwrap();
    let mut again = PgConnection::connect_with(&options).await.unwrap();
    again.execute("SELECT 1").await.unwrap();
}

async fn dump_has_schema_and_rows(server: &StaticServer, database: &str, n: &str) {
    let out = std::env::temp_dir().join(format!("lake-dump-{n}.sql"));
    let size = server.dump(database, &out).await.unwrap();
    let dump = std::fs::read_to_string(&out).unwrap();
    assert_eq!(size, dump.len() as u64);
    assert!(
        dump.contains("CREATE TABLE") && dump.contains("items"),
        "{dump}"
    );
    assert!(dump.contains("it's"), "rows as COPY text: {dump}");
    std::fs::remove_file(&out).unwrap();
}

#[tokio::test]
async fn stop_start_login_and_dump_on_a_fresh_database() {
    let Some(cfg) = ServerConfig::from_env(&env).unwrap() else {
        eprintln!("LAKE_OLTP_* unset: skipped");
        return;
    };
    let server = StaticServer::new(cfg.clone());
    let n = nonce();
    let database = format!("db_p8test_{n}");
    server.provision(&database).await.unwrap();
    let mut admin = admin_on(&cfg, &database).await;
    admin
        .execute("CREATE TABLE public.items (id int PRIMARY KEY, name text); INSERT INTO public.items VALUES (1, 'it''s'), (2, NULL)")
        .await
        .unwrap();
    drop(admin);
    let login = read_only_login(&n, &database);
    login_stop_and_start(&server, &cfg, &login).await;
    dump_has_schema_and_rows(&server, &database, &n).await;
    server.drop_database(&database).await.unwrap();
    let mut postgres = admin_on(&cfg, "postgres").await;
    let drop_role = format!("DROP ROLE IF EXISTS \"{}\"", login.role);
    postgres.execute(drop_role.as_str()).await.unwrap();
}
