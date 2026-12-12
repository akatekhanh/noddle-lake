//! `static_server`: every database instance is a database on one Postgres
//! server, reached with one admin login. The login is built in the data
//! plane from `LAKE_OLTP_URL`, or from `LAKE_OLTP_HOST` / `_PORT` / `_USER` /
//! `_PASSWORD` / `_ADMIN_DATABASE`; it never crosses the agent stream.
//!
//! The admin login is `lake_oltp_admin` (dev/oltp-init.sql): no superuser,
//! CREATEDB, CREATEROLE and REPLICATION only (ADR-037 default). Provisioning
//! hardens each database in the same step (see `harden`); per-database
//! session limits come from `LAKE_OLTP_STATEMENT_TIMEOUT` (default 60s) and
//! `LAKE_OLTP_IDLE_IN_TRANSACTION_TIMEOUT` (default 5min).

use std::fmt;

use async_trait::async_trait;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, Executor, PgConnection};

use super::session::PgSession;
use super::{pg_error, sqlstate};
use crate::domain::{DatabaseRoles, check_duration, check_ident, quote_ident};
use crate::ports::{OltpError, OltpProvider, OltpSession};

/// The admin login every provider connection uses when none is named.
pub const DEFAULT_ADMIN_USER: &str = "lake_oltp_admin";

/// Session limits set on every database (tier defaults): Postgres duration
/// text, `0` for none. The admin login's own role settings override them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseLimits {
    pub statement_timeout: String,
    pub idle_in_transaction_session_timeout: String,
}

impl Default for DatabaseLimits {
    fn default() -> Self {
        DatabaseLimits {
            statement_timeout: "60s".into(),
            idle_in_transaction_session_timeout: "5min".into(),
        }
    }
}

/// The admin login of the server. Debug never prints the password.
#[derive(Clone)]
pub struct ServerConfig {
    options: PgConnectOptions,
    summary: String,
    pub(super) limits: DatabaseLimits,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("server", &self.summary)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ServerConfig {
    fn eq(&self, other: &Self) -> bool {
        self.summary == other.summary
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{key} has an invalid value")]
pub struct ConfigError {
    pub key: &'static str,
}

impl ServerConfig {
    /// None when the environment names no OLTP server (the agent then runs
    /// no OLTP job kinds).
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Option<Self>, ConfigError> {
        let get = |key: &str| env(key).filter(|v| !v.is_empty());
        let duration = |key: &'static str, default: String| match get(key) {
            Some(v) => check_duration(&v)
                .map(|()| v)
                .map_err(|_| ConfigError { key }),
            None => Ok(default),
        };
        let base = DatabaseLimits::default();
        let limits = DatabaseLimits {
            statement_timeout: duration("LAKE_OLTP_STATEMENT_TIMEOUT", base.statement_timeout)?,
            idle_in_transaction_session_timeout: duration(
                "LAKE_OLTP_IDLE_IN_TRANSACTION_TIMEOUT",
                base.idle_in_transaction_session_timeout,
            )?,
        };
        if let Some(url) = get("LAKE_OLTP_URL") {
            let options: PgConnectOptions = url.parse().map_err(|_| ConfigError {
                key: "LAKE_OLTP_URL",
            })?;
            return Ok(Some(Self::new(options).with_limits(limits)));
        }
        let Some(password) = get("LAKE_OLTP_PASSWORD") else {
            return Ok(None);
        };
        let port = get("LAKE_OLTP_PORT").unwrap_or_else(|| "5443".into());
        let port: u16 = port.parse().map_err(|_| ConfigError {
            key: "LAKE_OLTP_PORT",
        })?;
        let options = PgConnectOptions::new()
            .host(&get("LAKE_OLTP_HOST").unwrap_or_else(|| "127.0.0.1".into()))
            .port(port)
            .username(&get("LAKE_OLTP_USER").unwrap_or_else(|| DEFAULT_ADMIN_USER.into()))
            .password(&password)
            .database(&get("LAKE_OLTP_ADMIN_DATABASE").unwrap_or_else(|| "postgres".into()));
        Ok(Some(Self::new(options).with_limits(limits)))
    }

    /// The same login with other per-database session limits.
    pub fn with_limits(mut self, limits: DatabaseLimits) -> Self {
        self.limits = limits;
        self
    }

    /// The per-database session limits provisioning sets.
    pub fn limits(&self) -> &DatabaseLimits {
        &self.limits
    }

    /// Host and port of the server.
    pub fn endpoint(&self) -> (String, u16) {
        (self.options.get_host().to_string(), self.options.get_port())
    }

    /// Admin options pointed at another database.
    pub(super) fn options_for(&self, database: &str) -> PgConnectOptions {
        self.options.clone().database(database)
    }

    fn new(options: PgConnectOptions) -> Self {
        let summary = format!(
            "{}@{}:{}",
            options.get_username(),
            options.get_host(),
            options.get_port()
        );
        ServerConfig {
            options,
            summary,
            limits: DatabaseLimits::default(),
        }
    }
}

pub struct StaticServer {
    pub(super) config: ServerConfig,
}

impl StaticServer {
    pub fn new(config: ServerConfig) -> Self {
        StaticServer { config }
    }

    pub(super) async fn admin(&self) -> Result<PgConnection, OltpError> {
        PgConnection::connect_with(&self.config.options)
            .await
            .map_err(pg_error("connect to the OLTP server"))
    }
}

fn roles_of(database: &str) -> Result<DatabaseRoles, OltpError> {
    DatabaseRoles::of(database).map_err(|e| OltpError::Refused(e.to_string()))
}

#[async_trait]
impl OltpProvider for StaticServer {
    /// Create the database when missing, then harden it (idempotent, so a
    /// provision cut short is finished by the retry).
    async fn provision(&self, database: &str) -> Result<(), OltpError> {
        let roles = roles_of(database)?;
        let mut admin = self.admin().await?;
        if !self.exists(database).await? {
            let create = format!("CREATE DATABASE {}", quote_ident(database));
            match admin.execute(create.as_str()).await {
                // Another agent created it first (duplicate_database).
                Err(e) if sqlstate(&e).as_deref() == Some("42P04") => {}
                other => other.map(drop).map_err(pg_error("create the database"))?,
            }
        }
        self.harden(&mut admin, database, &roles).await
    }

    async fn exists(&self, database: &str) -> Result<bool, OltpError> {
        check_ident(database).map_err(|e| OltpError::Refused(e.to_string()))?;
        let mut admin = self.admin().await?;
        let found: Option<i32> = sqlx::query_scalar("SELECT 1 FROM pg_database WHERE datname = $1")
            .bind(database)
            .fetch_optional(&mut admin)
            .await
            .map_err(pg_error("look up the database"))?;
        Ok(found.is_some())
    }

    async fn drop_database(&self, database: &str) -> Result<(), OltpError> {
        check_ident(database).map_err(|e| OltpError::Refused(e.to_string()))?;
        let mut admin = self.admin().await?;
        // A database with a replication slot cannot be dropped.
        sqlx::query(
            "SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots WHERE database = $1",
        )
        .bind(database)
        .execute(&mut admin)
        .await
        .map_err(pg_error("drop the database's replication slots"))?;
        let drop = format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            quote_ident(database)
        );
        admin
            .execute(drop.as_str())
            .await
            .map_err(pg_error("drop the database"))?;
        // Its owner and group roles go with it (none on an unhardened one).
        if let Ok(roles) = DatabaseRoles::of(database) {
            let names: Vec<String> = roles.all().iter().map(|r| quote_ident(r)).collect();
            let drop = format!("DROP ROLE IF EXISTS {}", names.join(", "));
            admin
                .execute(drop.as_str())
                .await
                .map_err(pg_error("drop the database's roles"))?;
        }
        Ok(())
    }

    async fn connect(&self, database: &str) -> Result<Box<dyn OltpSession>, OltpError> {
        check_ident(database).map_err(|e| OltpError::Refused(e.to_string()))?;
        let options = self.config.options.clone().database(database);
        let conn = PgConnection::connect_with(&options)
            .await
            .map_err(pg_error("connect to the database"))?;
        Ok(Box::new(PgSession::new(conn)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_from_parts_or_url_and_redacted() {
        let parts = |k: &str| match k {
            "LAKE_OLTP_PASSWORD" => Some("pw-secret".to_string()),
            "LAKE_OLTP_PORT" => Some("5999".to_string()),
            _ => None,
        };
        let c = ServerConfig::from_env(&parts).unwrap().unwrap();
        assert_eq!(c.summary, "lake_oltp_admin@127.0.0.1:5999");
        assert_eq!(c.limits(), &DatabaseLimits::default());
        assert!(!format!("{c:?}").contains("pw-secret"));
        let url = |k: &str| {
            (k == "LAKE_OLTP_URL").then(|| "postgres://u:pw-secret@h:1/postgres".to_string())
        };
        let c = ServerConfig::from_env(&url).unwrap().unwrap();
        assert_eq!(c.summary, "u@h:1");
        assert!(ServerConfig::from_env(&|_| None).unwrap().is_none());
        let bad = |k: &str| (k == "LAKE_OLTP_URL").then(|| "::nope".to_string());
        assert!(ServerConfig::from_env(&bad).is_err());
    }

    #[test]
    fn limits_from_env_are_checked() {
        let set = |k: &str| match k {
            "LAKE_OLTP_PASSWORD" => Some("pw".to_string()),
            "LAKE_OLTP_STATEMENT_TIMEOUT" => Some("30s".to_string()),
            "LAKE_OLTP_IDLE_IN_TRANSACTION_TIMEOUT" => Some("0".to_string()),
            _ => None,
        };
        let c = ServerConfig::from_env(&set).unwrap().unwrap();
        assert_eq!(c.limits().statement_timeout, "30s");
        assert_eq!(c.limits().idle_in_transaction_session_timeout, "0");
        let bad = |k: &str| match k {
            "LAKE_OLTP_PASSWORD" => Some("pw".to_string()),
            "LAKE_OLTP_STATEMENT_TIMEOUT" => Some("60s'; x".to_string()),
            _ => None,
        };
        let err = ServerConfig::from_env(&bad).unwrap_err();
        assert_eq!(err.key, "LAKE_OLTP_STATEMENT_TIMEOUT");
    }
}
