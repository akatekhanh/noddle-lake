//! Foreign catalogs (ADR-032, AC-FED-01, business-spec securables.catalog):
//! a read-only mirror of one database behind a POSTGRESQL or MYSQL
//! connection. The catalog keeps the connection and the remote database;
//! its schemas and tables are listed from the remote database by the data
//! plane on demand and cached here as ordinary schema and table rows, so
//! grants, READ METADATA and row filters and column masks work as for
//! managed tables. Pure: rules and shapes only.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use lake_kernel::domain::{DomainError, Name};

use super::objects::ConnectionType;
use super::{Catalog, Table};

/// `table_type` of a table mirrored from a foreign catalog.
pub const FOREIGN_TABLE_TYPE: &str = "FOREIGN";

/// The one option a foreign catalog takes (CreateCatalog.options).
pub const DATABASE_OPTION: &str = "database";

/// How long a listing of the remote database is served before the data
/// plane is asked again.
pub const METADATA_TTL_SECS: i64 = 600;

/// How long a failed listing is kept before the data plane is asked again
/// (a database instance still provisioning, a remote database briefly down).
pub const ERROR_RETRY_SECS: i64 = 60;

/// How long a data plane may hold a claimed listing before another may take it.
pub const SYNC_LEASE_SECS: i64 = 60;

/// Most schemas and tables one listing may carry; the rest is left out.
pub const MAX_REMOTE_SCHEMAS: usize = 1000;
pub const MAX_REMOTE_TABLES: usize = 10_000;
pub const MAX_REMOTE_COLUMNS: usize = 1600;

/// The refusal of every write into a foreign catalog (read-only mirror).
pub const READ_ONLY: &str = "PERMISSION_DENIED: a foreign catalog is a read-only mirror of a remote database; write to the database itself.";

/// A foreign table is read through a SQL warehouse, never through Iceberg
/// REST or storage credentials (it has no files in the lake).
pub const NOT_A_LAKE_TABLE: &str = "INVALID_PARAMETER_VALUE: a foreign table has no Iceberg metadata or storage; read it with SELECT on a SQL warehouse.";

/// How the data plane reaches a foreign catalog's database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForeignOrigin {
    /// A POSTGRESQL or MYSQL connection (createCatalog with
    /// connection_name); its password stays in the data plane's store.
    Connection {
        id: Uuid,
        /// The connection's current name (resolved when the catalog is read).
        name: String,
    },
    /// A database instance's own database, registered by the platform
    /// (ADR-032 part 3, `foreign_managed`): the data plane reads it with a
    /// short-lived read-only login it issues itself.
    DatabaseInstance { id: Uuid },
}

/// What a foreign catalog mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignSource {
    pub origin: ForeignOrigin,
    /// The remote database (options.database).
    pub database: String,
}

impl ForeignSource {
    /// The connection it reads through, if any.
    pub fn connection_id(&self) -> Option<Uuid> {
        match &self.origin {
            ForeignOrigin::Connection { id, .. } => Some(*id),
            ForeignOrigin::DatabaseInstance { .. } => None,
        }
    }

    /// The connection's name (CatalogInfo.connection_name), if any.
    pub fn connection_name(&self) -> Option<&str> {
        match &self.origin {
            ForeignOrigin::Connection { name, .. } => Some(name),
            ForeignOrigin::DatabaseInstance { .. } => None,
        }
    }

    /// The database instance it mirrors, when the platform registered it.
    pub fn instance_id(&self) -> Option<Uuid> {
        match &self.origin {
            ForeignOrigin::DatabaseInstance { id } => Some(*id),
            ForeignOrigin::Connection { .. } => None,
        }
    }
}

/// Whether a connection of this type can back a foreign catalog.
pub fn supports_foreign_catalog(t: ConnectionType) -> bool {
    matches!(t, ConnectionType::Postgresql | ConnectionType::Mysql)
}

/// The DuckDB scanner a connection type is read with (ADR-032).
pub fn connection_type_name(t: ConnectionType) -> &'static str {
    match t {
        ConnectionType::Postgresql => "POSTGRESQL",
        ConnectionType::Mysql => "MYSQL",
        ConnectionType::Http => "HTTP",
        ConnectionType::OpenaiCompatible => "OPENAI_COMPATIBLE",
        ConnectionType::Kafka => "KAFKA",
    }
}

/// CreateCatalog.options of a foreign catalog: `database` is required and
/// is the only option.
pub fn check_options(options: &BTreeMap<String, String>) -> Result<String, DomainError> {
    if let Some(other) = options.keys().find(|k| k.as_str() != DATABASE_OPTION) {
        return Err(DomainError::Invalid(format!(
            "a foreign catalog takes only the option {DATABASE_OPTION}; {other} is not one"
        )));
    }
    let database = options
        .get(DATABASE_OPTION)
        .map(|d| d.trim())
        .filter(|d| !d.is_empty())
        .ok_or_else(|| {
            DomainError::Invalid(format!(
                "a foreign catalog needs options.{DATABASE_OPTION}, the remote database to mirror"
            ))
        })?;
    if database.chars().any(char::is_control) || database.len() > 255 {
        return Err(DomainError::Invalid(format!(
            "{database:?} is not a database name"
        )));
    }
    Ok(database.to_string())
}

/// Whether the catalog mirrors a remote database.
pub fn is_foreign(c: &Catalog) -> bool {
    c.foreign.is_some()
}

/// Whether the table is a foreign catalog's mirrored table.
pub fn is_foreign_table(t: &Table) -> bool {
    t.table_type == FOREIGN_TABLE_TYPE
}

/// The sync state the catalog keeps per foreign catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncState {
    /// When the last listing landed (with or without an error).
    pub synced_at: Option<DateTime<Utc>>,
    /// When a listing was asked for and is still pending.
    pub requested_at: Option<DateTime<Utc>>,
    /// The last listing's failure, as the data plane reported it.
    pub error: Option<String>,
}

/// What to do about a foreign catalog's cached listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// Listed within the TTL.
    Fresh,
    /// A listing is pending already.
    Pending { listed_before: bool },
    /// Stale or never listed: ask the data plane.
    Stale { listed_before: bool },
}

/// The listing's freshness at `now`.
pub fn freshness(state: Option<&SyncState>, now: DateTime<Utc>) -> Freshness {
    let Some(s) = state else {
        return Freshness::Stale {
            listed_before: false,
        };
    };
    let listed_before = s.synced_at.is_some();
    if s.requested_at.is_some() {
        return Freshness::Pending { listed_before };
    }
    let ttl = if s.error.is_some() {
        ERROR_RETRY_SECS
    } else {
        METADATA_TTL_SECS
    };
    match s.synced_at {
        Some(at) if now - at < Duration::seconds(ttl) => Freshness::Fresh,
        _ => Freshness::Stale { listed_before },
    }
}

/// One column as the data plane listed it (DuckDB's type name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
}

/// One remote table or view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteTable {
    pub name: String,
    pub columns: Vec<RemoteColumn>,
}

/// One remote schema with its tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSchema {
    pub name: String,
    pub tables: Vec<RemoteTable>,
}

/// A listing of the remote database, cut to the limits: names a level
/// cannot have (Name rules) and duplicates are left out, and so is
/// everything past MAX_REMOTE_SCHEMAS, MAX_REMOTE_TABLES and
/// MAX_REMOTE_COLUMNS.
pub fn bounded(schemas: Vec<RemoteSchema>) -> Vec<RemoteSchema> {
    let mut seen = BTreeSet::new();
    let mut tables_left = MAX_REMOTE_TABLES;
    let mut out = Vec::new();
    for mut s in schemas {
        if out.len() >= MAX_REMOTE_SCHEMAS || tables_left == 0 {
            break;
        }
        if Name::parse(&s.name).is_err() || !seen.insert(s.name.clone()) {
            continue;
        }
        let mut names = BTreeSet::new();
        s.tables
            .retain(|t| Name::parse(&t.name).is_ok() && names.insert(t.name.clone()));
        s.tables.truncate(tables_left);
        tables_left -= s.tables.len();
        for t in &mut s.tables {
            t.columns.truncate(MAX_REMOTE_COLUMNS);
        }
        out.push(s);
    }
    out
}

/// A DuckDB type name as the Iceberg primitive the catalog stores, so
/// column listings and the policy type check read foreign tables like
/// managed ones. Types Iceberg has no primitive for keep their own name.
pub fn iceberg_type(duckdb_type: &str) -> String {
    let t = duckdb_type.trim().to_ascii_uppercase();
    let mapped = match t.as_str() {
        "BOOLEAN" | "BOOL" => "boolean",
        "TINYINT" | "SMALLINT" | "INTEGER" | "INT" | "UTINYINT" | "USMALLINT" => "int",
        "BIGINT" | "UINTEGER" | "UBIGINT" | "HUGEINT" | "UHUGEINT" => "long",
        "FLOAT" | "REAL" => "float",
        "DOUBLE" => "double",
        "VARCHAR" | "TEXT" | "STRING" | "JSON" | "ENUM" => "string",
        "UUID" => "uuid",
        "DATE" => "date",
        "TIME" | "TIME WITH TIME ZONE" => "time",
        "TIMESTAMP" | "DATETIME" | "TIMESTAMP_S" | "TIMESTAMP_MS" => "timestamp",
        "TIMESTAMP_NS" => "timestamp_ns",
        "TIMESTAMP WITH TIME ZONE" | "TIMESTAMPTZ" => "timestamptz",
        "BLOB" | "BYTEA" => "binary",
        _ if t.starts_with("DECIMAL") || t.starts_with("NUMERIC") => {
            return t.to_ascii_lowercase().replace("numeric", "decimal");
        }
        _ if t.starts_with("VARCHAR") => "string",
        _ => return duckdb_type.trim().to_ascii_lowercase(),
    };
    mapped.to_string()
}

/// The Iceberg-shaped metadata a foreign table keeps: one schema with the
/// remote columns, so getTable lists them and policies type-check them.
pub fn table_metadata(columns: &[RemoteColumn]) -> Value {
    let fields: Vec<Value> = columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            json!({
                "id": i + 1,
                "name": c.name,
                "required": !c.nullable,
                "type": iceberg_type(&c.data_type),
            })
        })
        .collect();
    json!({
        "current-schema-id": 0,
        "schemas": [{ "schema-id": 0, "type": "struct", "fields": fields }],
    })
}

/// Column names of a foreign table's metadata, in order.
pub fn column_names(metadata: Option<&Value>) -> Vec<String> {
    metadata
        .and_then(|m| m.pointer("/schemas/0/fields"))
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| f.get("name").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, t: &str) -> RemoteColumn {
        RemoteColumn {
            name: name.into(),
            data_type: t.into(),
            nullable: true,
        }
    }

    #[test]
    fn the_database_option_is_required_and_alone() {
        let mut o = BTreeMap::new();
        assert!(check_options(&o).is_err());
        o.insert("database".to_string(), " shop ".to_string());
        assert_eq!(check_options(&o).unwrap(), "shop");
        o.insert("host".to_string(), "x".to_string());
        assert!(check_options(&o).is_err());
    }

    #[test]
    fn only_postgres_and_mysql_back_a_foreign_catalog() {
        assert!(supports_foreign_catalog(ConnectionType::Postgresql));
        assert!(supports_foreign_catalog(ConnectionType::Mysql));
        assert!(!supports_foreign_catalog(ConnectionType::Kafka));
        assert!(!supports_foreign_catalog(ConnectionType::Http));
    }

    #[test]
    fn freshness_follows_the_ttl_and_pending_requests() {
        let now = Utc::now();
        assert_eq!(
            freshness(None, now),
            Freshness::Stale {
                listed_before: false
            }
        );
        let fresh = SyncState {
            synced_at: Some(now - Duration::seconds(5)),
            ..Default::default()
        };
        assert_eq!(freshness(Some(&fresh), now), Freshness::Fresh);
        let old = SyncState {
            synced_at: Some(now - Duration::seconds(METADATA_TTL_SECS + 1)),
            ..Default::default()
        };
        assert_eq!(
            freshness(Some(&old), now),
            Freshness::Stale {
                listed_before: true
            }
        );
        let pending = SyncState {
            requested_at: Some(now),
            ..Default::default()
        };
        assert_eq!(
            freshness(Some(&pending), now),
            Freshness::Pending {
                listed_before: false
            }
        );
        let failed = SyncState {
            synced_at: Some(now - Duration::seconds(ERROR_RETRY_SECS + 1)),
            error: Some("connection refused".into()),
            ..Default::default()
        };
        assert_eq!(
            freshness(Some(&failed), now),
            Freshness::Stale {
                listed_before: true
            }
        );
    }

    #[test]
    fn duckdb_types_become_iceberg_primitives() {
        assert_eq!(iceberg_type("INTEGER"), "int");
        assert_eq!(iceberg_type("BIGINT"), "long");
        assert_eq!(iceberg_type("VARCHAR"), "string");
        assert_eq!(iceberg_type("DECIMAL(10,2)"), "decimal(10,2)");
        assert_eq!(iceberg_type("TIMESTAMP WITH TIME ZONE"), "timestamptz");
        assert_eq!(iceberg_type("INTEGER[]"), "integer[]");
        let m = table_metadata(&[col("id", "BIGINT"), col("email", "VARCHAR")]);
        assert_eq!(column_names(Some(&m)), vec!["id", "email"]);
        let cols = super::super::policy::TableColumns::from_iceberg_metadata(Some(&m));
        assert!(cols.resolve("email").is_some());
    }

    #[test]
    fn a_listing_drops_bad_names_and_duplicates() {
        let t = |n: &str| RemoteTable {
            name: n.into(),
            columns: vec![col("a", "INTEGER")],
        };
        let listing = vec![
            RemoteSchema {
                name: "public".into(),
                tables: vec![t("orders"), t("orders"), t("bad.name")],
            },
            RemoteSchema {
                name: "public".into(),
                tables: vec![t("x")],
            },
        ];
        let out = bounded(listing);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].tables.len(), 1);
    }
}
