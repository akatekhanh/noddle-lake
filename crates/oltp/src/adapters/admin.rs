//! DatabaseAdmin on the static server: stopping and starting a database,
//! short-lived logins, and the logical dump (in `dump`).
//!
//! Stop is `REVOKE CONNECT ... FROM PUBLIC` plus `ALLOW_CONNECTIONS false`
//! (which also holds off the logins issued earlier) and the termination of
//! every open session; start allows connections again (each login keeps its
//! own CONNECT grant). Logins are roles named `<prefix><nonce>` with
//! `VALID UNTIL`; issuing one first drops the database's expired ones, after
//! handing whatever they created to the admin login.

use std::path::Path;

use async_trait::async_trait;
use sqlx::{Connection, Executor, PgConnection};

use super::pg_error;
use super::static_server::StaticServer;
use crate::domain::{check_ident, quote_ident, quote_literal};
use crate::ports::{DatabaseAdmin, Login, OltpError};

fn refuse(e: crate::domain::DomainError) -> OltpError {
    OltpError::Refused(e.to_string())
}

/// Run statements one by one on `conn`.
async fn run_all(
    conn: &mut PgConnection,
    step: &'static str,
    sql: &[String],
) -> Result<(), OltpError> {
    for statement in sql {
        conn.execute(statement.as_str())
            .await
            .map_err(pg_error(step))?;
    }
    Ok(())
}

/// Schemas a login may use: everything but Postgres' own.
const USER_SCHEMAS: &str = "SELECT nspname FROM pg_namespace \
     WHERE nspname NOT IN ('pg_catalog', 'information_schema') \
     AND nspname NOT LIKE 'pg\\_%'";

/// Grants inside the database for one login.
fn schema_grants(schema: &str, role: &str, write: bool) -> Vec<String> {
    let (s, r) = (quote_ident(schema), quote_ident(role));
    let mut sql = vec![
        format!("GRANT USAGE ON SCHEMA {s} TO {r}"),
        format!("GRANT SELECT ON ALL TABLES IN SCHEMA {s} TO {r}"),
        format!("GRANT SELECT ON ALL SEQUENCES IN SCHEMA {s} TO {r}"),
    ];
    if write {
        sql.extend([
            format!("GRANT CREATE ON SCHEMA {s} TO {r}"),
            format!(
                "GRANT INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER ON ALL TABLES IN SCHEMA {s} TO {r}"
            ),
            format!("GRANT USAGE, UPDATE ON ALL SEQUENCES IN SCHEMA {s} TO {r}"),
        ]);
    }
    sql
}

impl StaticServer {
    async fn connect_to(&self, database: &str) -> Result<PgConnection, OltpError> {
        check_ident(database).map_err(refuse)?;
        PgConnection::connect_with(&self.config.options_for(database))
            .await
            .map_err(pg_error("connect to the database"))
    }

    /// Expired logins of the database go: their sessions end, what they
    /// own passes to the admin login, then the role is dropped.
    async fn drop_expired(&self, admin: &mut PgConnection, login: &Login) -> Result<(), OltpError> {
        let pattern = format!("{}%", login.role_prefix.replace('_', "\\_"));
        let expired: Vec<String> = sqlx::query_scalar(
            "SELECT rolname::text FROM pg_roles WHERE rolname LIKE $1 AND rolvaliduntil < now()",
        )
        .bind(&pattern)
        .fetch_all(&mut *admin)
        .await
        .map_err(pg_error("list expired logins"))?;
        if expired.is_empty() {
            return Ok(());
        }
        let mut db = self.connect_to(&login.database).await?;
        for role in expired {
            check_ident(&role).map_err(refuse)?;
            let r = quote_ident(&role);
            sqlx::query(
                "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename = $1",
            )
            .bind(&role)
            .execute(&mut *admin)
            .await
            .map_err(pg_error("end an expired login's sessions"))?;
            let sql = [
                format!("REASSIGN OWNED BY {r} TO CURRENT_USER"),
                format!("DROP OWNED BY {r}"),
            ];
            run_all(&mut db, "hand over an expired login's objects", &sql).await?;
            run_all(
                admin,
                "drop an expired login",
                &[format!("DROP ROLE IF EXISTS {r}")],
            )
            .await?;
        }
        Ok(())
    }

    /// CREATE ROLE and the database-level grants, on the admin connection.
    async fn create_login(&self, admin: &mut PgConnection, login: &Login) -> Result<(), OltpError> {
        let until: String = sqlx::query_scalar(
            "SELECT to_char(to_timestamp($1::float8) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') || '+00'",
        )
        .bind(login.valid_until as f64)
        .fetch_one(&mut *admin)
        .await
        .map_err(pg_error("format the login's expiry"))?;
        let (r, d) = (quote_ident(&login.role), quote_ident(&login.database));
        let limit = login.database_connection_limit.max(1);
        let temporary = if login.write { ", TEMPORARY" } else { "" };
        let sql = [
            format!(
                "CREATE ROLE {r} LOGIN NOINHERIT PASSWORD {} VALID UNTIL {} CONNECTION LIMIT {limit}",
                quote_literal(&login.password),
                quote_literal(&until)
            ),
            format!("ALTER DATABASE {d} CONNECTION LIMIT {limit}"),
            format!("REVOKE CONNECT, TEMPORARY ON DATABASE {d} FROM PUBLIC"),
            format!("GRANT CONNECT{temporary} ON DATABASE {d} TO {r}"),
        ];
        run_all(admin, "create the login", &sql).await
    }
}

#[async_trait]
impl DatabaseAdmin for StaticServer {
    fn endpoint(&self) -> (String, u16) {
        self.config.endpoint()
    }

    async fn set_connections(&self, database: &str, allow: bool) -> Result<u64, OltpError> {
        check_ident(database).map_err(refuse)?;
        let d = quote_ident(database);
        let mut admin = self.admin().await?;
        if allow {
            let sql = [format!("ALTER DATABASE {d} ALLOW_CONNECTIONS true")];
            run_all(&mut admin, "start the database", &sql).await?;
            return Ok(0);
        }
        let sql = [
            format!("REVOKE CONNECT ON DATABASE {d} FROM PUBLIC"),
            format!("ALTER DATABASE {d} ALLOW_CONNECTIONS false"),
        ];
        run_all(&mut admin, "stop the database", &sql).await?;
        let ended: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = $1 AND pid <> pg_backend_pid()) ended",
        )
        .bind(database)
        .fetch_one(&mut admin)
        .await
        .map_err(pg_error("end the database's sessions"))?;
        Ok(u64::try_from(ended).unwrap_or(0))
    }

    async fn issue_login(&self, login: &Login) -> Result<(), OltpError> {
        check_ident(&login.database).map_err(refuse)?;
        check_ident(&login.role).map_err(refuse)?;
        if !login.role.starts_with(&login.role_prefix) || login.role_prefix.is_empty() {
            return Err(OltpError::Refused(
                "the login is not named after its database".into(),
            ));
        }
        let mut admin = self.admin().await?;
        self.drop_expired(&mut admin, login).await?;
        self.create_login(&mut admin, login).await?;
        let mut db = self.connect_to(&login.database).await?;
        let schemas: Vec<String> = sqlx::query_scalar(USER_SCHEMAS)
            .fetch_all(&mut db)
            .await
            .map_err(pg_error("list the database's schemas"))?;
        for schema in schemas {
            run_all(
                &mut db,
                "grant the login",
                &schema_grants(&schema, &login.role, login.write),
            )
            .await?;
        }
        Ok(())
    }

    async fn dump(&self, database: &str, out: &Path) -> Result<u64, OltpError> {
        let mut db = self.connect_to(database).await?;
        super::dump::dump(&mut db, database, out).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_logins_get_no_write_grants() {
        let read = schema_grants("app", "nl_x", false).join(";");
        assert!(read.contains("GRANT SELECT ON ALL TABLES IN SCHEMA \"app\" TO \"nl_x\""));
        assert!(!read.contains("INSERT") && !read.contains("CREATE"));
        let write = schema_grants("app", "nl_x", true).join(";");
        assert!(
            write.contains("INSERT, UPDATE, DELETE") && write.contains("GRANT CREATE ON SCHEMA")
        );
    }
}
