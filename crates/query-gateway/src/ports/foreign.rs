//! Foreign catalogs (ADR-032) as the gateway sees them: what the control
//! plane says about a statement's foreign tables, the listings it hands
//! out, and the engine that lists a remote database. Never a secret: the
//! connection's password comes from this data plane's secret store.

use std::collections::BTreeMap;

use lake_worker::federation::ForeignAttach;
use uuid::Uuid;

use super::warehouse::ControlError;

/// A foreign catalog's connection (non-secret options only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignConnection {
    pub catalog: String,
    /// The nil UUID for a database instance's catalog.
    pub connection_id: Uuid,
    /// A database instance's catalog (ADR-032 part 3): the database is
    /// read with a login this data plane issues, not a stored password.
    pub instance_id: Option<Uuid>,
    /// `POSTGRESQL` or `MYSQL`.
    pub connection_type: String,
    pub options: BTreeMap<String, String>,
    pub database: String,
}

/// One table of a foreign catalog a statement names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignTableRef {
    /// `catalog.schema.table`.
    pub full_name: String,
    pub catalog: String,
    pub table_id: Uuid,
    /// The catalog's cached columns, in order.
    pub columns: Vec<String>,
}

/// The foreign part of a statement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignReads {
    pub connections: Vec<ForeignConnection>,
    pub tables: Vec<ForeignTableRef>,
}

/// A listing the control plane asks this data plane to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingWork {
    pub catalog_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub connection: ForeignConnection,
}

/// One remote column (DuckDB type name).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ListedColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ListedTable {
    pub name: String,
    pub columns: Vec<ListedColumn>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ListedSchema {
    pub name: String,
    pub tables: Vec<ListedTable>,
}

/// The control plane's listing channel (service token only).
#[async_trait::async_trait]
pub trait ListingChannel: Send + Sync {
    /// Pending listings (of `account` when this gateway serves one).
    async fn claim_listings(&self, account: Option<Uuid>)
    -> Result<Vec<ListingWork>, ControlError>;
    /// One listing's result: schemas (M1 only), or why it failed.
    async fn report_listing(
        &self,
        work: &ListingWork,
        result: Result<Vec<ListedSchema>, String>,
    ) -> Result<(), ControlError>;
}

/// Lists a remote database: schemas, tables and column types only.
#[async_trait::async_trait]
pub trait RemoteLister: Send + Sync {
    /// The error text never carries the password.
    async fn list(&self, attach: ForeignAttach) -> Result<Vec<ListedSchema>, String>;
}
