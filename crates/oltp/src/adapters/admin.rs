//! DatabaseAdmin on the static server: stopping and starting a database,
//! short-lived logins, and the logical dump (in `dump`).
//!
//! Stop is `REVOKE CONNECT ... FROM PUBLIC` plus `ALLOW_CONNECTIONS false`
//! (which also holds off the logins issued earlier) and the termination of
//! every open session; start allows connections again. Logins are roles
//! named `<prefix><nonce>` with `VALID UNTIL`; each joins the database's
//! `_rw` or `_ro` group (`harden`) and takes it as its session role, so what
//! it creates belongs to the group and it holds no grant of its own. Issuing
//! one first hardens a database that missed it, then drops the database's
//! expired logins, after handing whatever they created to its owner role.

use std::path::Path;

use async_trait::async_trait;
use sqlx::{Connection, PgConnection};

use super::harden::{USER_SCHEMAS, gaps, run_all, run_tolerant, schema_grants};
use super::pg_error;
use super::static_server::StaticServer;
use crate::domain::{DatabaseRoles, check_ident, quote_ident, quote_literal};
use crate::ports::{DatabaseAdmin, Login, OltpError};

fn refuse(e: crate::domain::DomainError) -> OltpError {
    OltpError::Refused(e.to_string())
}

impl StaticServer {
    pub(super) async fn connect_to(&self, database: &str) -> Result<PgConnection, OltpError> {
        check_ident(database).map_err(refuse)?;
        PgConnection::connect_with(&self.config.options_for(database))
            .await
            .map_err(pg_error("connect to the database"))
    }

    /// Harden the database when the catalog shows it missed it (made before
    /// hardening existed, or a provision cut short).
    async fn ensure_hardened(
        &self,
        admin: &mut PgConnection,
        database: &str,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let Some(state) = self.state(admin, database).await? else {
            return Err(OltpError::Unavailable(
                "look up the database: SQLSTATE 3D000".into(),
            ));
        };
        if gaps(&state, roles, &self.config.limits).is_empty() {
            return Ok(());
        }
        self.harden(admin, database, roles).await
    }

    /// Expired logins of the database go: their sessions end, what they
    /// own passes to the database's owner role, then the role is dropped.
    async fn drop_expired(
        &self,
        admin: &mut PgConnection,
        login: &Login,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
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
                format!("REASSIGN OWNED BY {r} TO {}", quote_ident(&roles.owner)),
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

    /// CREATE ROLE and its group membership, on the admin connection. The
    /// admin keeps INHERIT and SET on the login, so it can hand over what the
    /// login owns when it expires.
    async fn create_login(
        &self,
        admin: &mut PgConnection,
        login: &Login,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let until: String = sqlx::query_scalar(
            "SELECT to_char(to_timestamp($1::float8) AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') || '+00'",
        )
        .bind(login.valid_until as f64)
        .fetch_one(&mut *admin)
        .await
        .map_err(pg_error("format the login's expiry"))?;
        let (r, d) = (quote_ident(&login.role), quote_ident(&login.database));
        let group = roles.group(login.write);
        let limit = login.database_connection_limit.max(1);
        let sql = [
            format!(
                "CREATE ROLE {r} LOGIN NOINHERIT PASSWORD {} VALID UNTIL {} CONNECTION LIMIT {limit}",
                quote_literal(&login.password),
                quote_literal(&until)
            ),
            format!("GRANT {r} TO CURRENT_USER WITH INHERIT TRUE, SET TRUE"),
            // INHERIT for the group's CONNECT (the login itself is
            // NOINHERIT); SET for the session role below.
            format!(
                "GRANT {} TO {r} WITH INHERIT TRUE, SET TRUE",
                quote_ident(group)
            ),
            format!("ALTER ROLE {r} SET role = {}", quote_literal(group)),
            format!("ALTER DATABASE {d} CONNECTION LIMIT {limit}"),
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
        let roles = DatabaseRoles::of(&login.database).map_err(refuse)?;
        let mut admin = self.admin().await?;
        self.ensure_hardened(&mut admin, &login.database, &roles)
            .await?;
        self.drop_expired(&mut admin, login, &roles).await?;
        self.create_login(&mut admin, login, &roles).await?;
        // Objects the default privileges missed (made by older logins or by
        // hand) still reach the login's group.
        let group = roles.group(login.write);
        let mut db = self.connect_to(&login.database).await?;
        let schemas: Vec<String> = sqlx::query_scalar(USER_SCHEMAS)
            .fetch_all(&mut db)
            .await
            .map_err(pg_error("list the database's schemas"))?;
        for schema in schemas {
            run_tolerant(
                &mut db,
                "grant the login's group",
                &schema_grants(&schema, group, login.write),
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
