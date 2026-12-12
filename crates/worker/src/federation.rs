//! Federated reads (ADR-032, AC-FED-01): a foreign catalog's remote
//! database attached READ_ONLY through DuckDB's postgres or mysql scanner.
//! Pure: it renders the session steps the warehouse engine runs before the
//! after-attach lockdown, the listing query, and the one network endpoint
//! the run needs.
//!
//! - Extensions: the scanners join the pinned set (`plan::EXTENSIONS`, ADR-006)
//!   as `FEDERATION_EXTENSIONS`: core DuckDB extensions, installed and loaded
//!   explicitly like the others (autoinstall and autoload stay off, community
//!   extensions stay refused), and only when a run reads a foreign catalog.
//! - Credentials: the connection's password comes from the data plane's
//!   secret store and lives in a TEMPORARY secret of this one DuckDB
//!   connection (never on disk, gone with the statement); Debug output,
//!   step logs and error messages never carry it (`redact`).
//! - Network: the session opens exactly the connection's `host:port`
//!   (`Egress`) - the connection string is built from those two options and
//!   the database only, never from other libpq or MySQL parameters - and the
//!   after-attach lockdown (enable_external_access off, lock_configuration)
//!   keeps the statement from attaching anything else. Where the engine runs
//!   in a network sandbox (ADR-020), `Egress` is the one rule it opens for
//!   the run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::session::plan::{Step, StepKind};
use crate::sql::{ident, literal};

/// The scanners, pinned with the worker's extension set (ADR-006).
pub const FEDERATION_EXTENSIONS: &[&str] = &["postgres", "mysql"];

/// Schemas a listing leaves out (the remote database's own catalogs).
const SYSTEM_SCHEMAS: &[&str] = &[
    "information_schema",
    "pg_catalog",
    "pg_toast",
    "mysql",
    "performance_schema",
    "sys",
];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FederationError {
    #[error("connection type {0} cannot back a foreign catalog")]
    Unsupported(String),
    #[error("the connection has no {0} option")]
    Missing(&'static str),
    #[error("the connection's {0} option is not valid")]
    Invalid(&'static str),
}

/// Which scanner reads the remote database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RemoteKind {
    Postgres,
    Mysql,
}

impl RemoteKind {
    /// From a connection type (`POSTGRESQL`, `MYSQL`).
    pub fn parse(connection_type: &str) -> Result<Self, FederationError> {
        match connection_type.to_ascii_uppercase().as_str() {
            "POSTGRESQL" => Ok(Self::Postgres),
            "MYSQL" => Ok(Self::Mysql),
            other => Err(FederationError::Unsupported(other.to_string())),
        }
    }

    /// The DuckDB extension, also the secret and ATTACH type.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }

    fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::Mysql => 3306,
        }
    }
}

/// The one endpoint a federated run reaches.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Egress {
    pub host: String,
    pub port: u16,
}

impl fmt::Display for Egress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.port)
    }
}

/// One foreign catalog attached for a run.
#[derive(Clone, PartialEq, Eq)]
pub struct ForeignAttach {
    /// The engine alias (the warehouse's `lake_<catalog>`).
    pub alias: String,
    pub kind: RemoteKind,
    pub egress: Egress,
    pub user: String,
    pub database: String,
    /// From the data plane's secret store; never printed.
    password: Option<String>,
    pub secret_name: String,
}

impl fmt::Debug for ForeignAttach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ForeignAttach")
            .field("alias", &self.alias)
            .field("kind", &self.kind)
            .field("egress", &self.egress)
            .field("database", &self.database)
            .finish_non_exhaustive()
    }
}

/// A host name or address: letters, digits, '.', '-', '_' and ':' (IPv6).
fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

impl ForeignAttach {
    /// From the connection's non-secret options (`host`, `port`, `user`),
    /// the database and the password from the secret store.
    pub fn new(
        alias: &str,
        connection_type: &str,
        options: &BTreeMap<String, String>,
        database: &str,
        password: Option<String>,
    ) -> Result<Self, FederationError> {
        let kind = RemoteKind::parse(connection_type)?;
        let host = options
            .get("host")
            .map(|h| h.trim().to_string())
            .ok_or(FederationError::Missing("host"))?;
        if !valid_host(&host) {
            return Err(FederationError::Invalid("host"));
        }
        let port = match options.get("port").map(|p| p.trim()) {
            None | Some("") => kind.default_port(),
            Some(p) => p
                .parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or(FederationError::Invalid("port"))?,
        };
        let user = options
            .get("user")
            .or_else(|| options.get("username"))
            .cloned()
            .unwrap_or_default();
        Ok(Self {
            alias: alias.to_string(),
            kind,
            egress: Egress { host, port },
            user,
            database: database.to_string(),
            password: password.filter(|p| !p.is_empty()),
            secret_name: format!("{alias}_secret"),
        })
    }

    /// A TEMPORARY secret of this connection only (R-08: never on disk).
    pub fn secret_sql(&self) -> String {
        let mut fields = vec![
            format!("TYPE {}", self.kind.extension()),
            format!("HOST {}", literal(&self.egress.host)),
            format!("PORT {}", self.egress.port),
            format!("DATABASE {}", literal(&self.database)),
        ];
        if !self.user.is_empty() {
            fields.push(format!("USER {}", literal(&self.user)));
        }
        if let Some(p) = &self.password {
            fields.push(format!("PASSWORD {}", literal(p)));
        }
        format!(
            "CREATE OR REPLACE TEMPORARY SECRET {} ({})",
            ident(&self.secret_name),
            fields.join(", ")
        )
    }

    /// The remote database, read-only, through the secret.
    pub fn attach_sql(&self) -> String {
        format!(
            "ATTACH '' AS {} (TYPE {}, SECRET {}, READ_ONLY)",
            ident(&self.alias),
            self.kind.extension(),
            ident(&self.secret_name)
        )
    }

    /// Remove the password from a message (DuckDB errors may echo it).
    pub fn redact(&self, msg: &str) -> String {
        match &self.password {
            Some(p) => msg.replace(p.as_str(), "<redacted>"),
            None => msg.to_string(),
        }
    }

    /// Every schema, table and column of the attached database (DuckDB
    /// types), the remote database's own catalogs left out.
    pub fn listing_sql(&self) -> String {
        let skipped: Vec<String> = SYSTEM_SCHEMAS.iter().map(|s| literal(s)).collect();
        format!(
            "SELECT schema_name, table_name, column_name, data_type, is_nullable \
             FROM duckdb_columns() WHERE database_name = {} AND schema_name NOT IN ({}) \
             ORDER BY schema_name, table_name, column_index",
            literal(&self.alias),
            skipped.join(", ")
        )
    }
}

/// Remove every attach's password from a message.
pub fn redact_all(attaches: &[ForeignAttach], msg: &str) -> String {
    attaches.iter().fold(msg.to_string(), |m, a| a.redact(&m))
}

/// The steps that attach `attaches`, to run after the worker's early
/// lockdown and before its after-attach lockdown: the extension directory,
/// each needed scanner (INSTALL is a no-op when pre-staged), then one
/// secret and one READ_ONLY ATTACH per catalog.
pub fn steps(attaches: &[ForeignAttach], extension_dir: Option<&str>) -> Vec<Step> {
    if attaches.is_empty() {
        return vec![];
    }
    let mut steps = vec![];
    if let Some(dir) = extension_dir {
        steps.push(Step {
            kind: StepKind::ExtensionDir,
            label: "extension_directory".into(),
            sql: format!("SET extension_directory = {}", literal(dir)),
        });
    }
    let kinds: BTreeSet<RemoteKind> = attaches.iter().map(|a| a.kind).collect();
    for kind in kinds {
        for verb in ["INSTALL", "LOAD"] {
            steps.push(Step {
                kind: StepKind::Extension,
                label: format!("{verb} {}", kind.extension()),
                sql: format!("{verb} {}", kind.extension()),
            });
        }
    }
    for a in attaches {
        steps.push(Step {
            kind: StepKind::Secret,
            label: a.secret_name.clone(),
            sql: a.secret_sql(),
        });
        steps.push(Step {
            kind: StepKind::Attach,
            label: a.alias.clone(),
            sql: a.attach_sql(),
        });
    }
    steps
}

/// The endpoints a run opens, one per remote database.
pub fn egress(attaches: &[ForeignAttach]) -> Vec<Egress> {
    let set: BTreeSet<Egress> = attaches.iter().map(|a| a.egress.clone()).collect();
    set.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(host: &str, port: &str) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("host".to_string(), host.to_string()),
            ("port".to_string(), port.to_string()),
            ("user".to_string(), "reader".to_string()),
        ])
    }

    fn attach() -> ForeignAttach {
        ForeignAttach::new(
            "lake_shop",
            "POSTGRESQL",
            &options("db.internal", "5443"),
            "shop",
            Some("zz-pw-zz".into()),
        )
        .unwrap()
    }

    #[test]
    fn attaches_read_only_through_a_temporary_secret() {
        let a = attach();
        assert_eq!(
            a.attach_sql(),
            "ATTACH '' AS \"lake_shop\" (TYPE postgres, SECRET \"lake_shop_secret\", READ_ONLY)"
        );
        let secret = a.secret_sql();
        assert!(secret.starts_with("CREATE OR REPLACE TEMPORARY SECRET"));
        assert!(secret.contains("HOST 'db.internal', PORT 5443, DATABASE 'shop'"));
        assert_eq!(a.egress.to_string(), "db.internal:5443");
    }

    #[test]
    fn the_password_never_shows() {
        let a = attach();
        assert!(!format!("{a:?}").contains("zz-pw-zz"));
        let steps = steps(std::slice::from_ref(&a), Some("/ext"));
        assert!(!format!("{steps:?}").contains("zz-pw-zz"));
        assert_eq!(a.redact("bad password zz-pw-zz"), "bad password <redacted>");
    }

    #[test]
    fn loads_each_scanner_once_before_the_attaches() {
        let mysql = ForeignAttach::new("lake_m", "MYSQL", &options("m", ""), "app", None).unwrap();
        assert_eq!(mysql.egress.port, 3306);
        let s = steps(&[attach(), mysql, attach()], None);
        let labels: Vec<&str> = s.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(labels.iter().filter(|l| **l == "LOAD postgres").count(), 1);
        let load = labels.iter().position(|l| *l == "LOAD mysql").unwrap();
        let first_attach = labels.iter().position(|l| *l == "lake_shop").unwrap();
        assert!(load < first_attach);
    }

    #[test]
    fn refuses_bad_hosts_ports_and_types() {
        let bad_host = options("db; host=evil", "1");
        assert!(ForeignAttach::new("a", "POSTGRESQL", &bad_host, "d", None).is_err());
        assert!(ForeignAttach::new("a", "POSTGRESQL", &options("h", "x"), "d", None).is_err());
        assert!(ForeignAttach::new("a", "KAFKA", &options("h", "1"), "d", None).is_err());
        assert!(ForeignAttach::new("a", "MYSQL", &BTreeMap::new(), "d", None).is_err());
    }
}
