//! The query gateway's channel for foreign catalogs (ADR-032, AC-FED-01).
//! The control plane never connects to a remote database; the data plane
//! does, with the connection's secret from its own store:
//!
//! - `foreign_tables`: for a warehouse statement, which of the tables it
//!   names are in foreign catalogs - their ids (the gateway resolves SELECT
//!   and the caller's row filters and column masks with resolvePolicies),
//!   their cached columns, and each catalog's connection (type, non-secret
//!   options, database). A table of a foreign catalog the cached listing
//!   does not have is NOT_FOUND, so the engine never reads a remote table
//!   the catalog does not govern.
//! - `claim_foreign` / `apply_foreign`: pending listings for the gateway to
//!   run, and the listing (schemas, tables, column types: M1) it reports
//!   back, applied as rows and tuples in the asking workspace's tenant.

use std::collections::BTreeMap;

use chrono::Duration;
use uuid::Uuid;

use super::gateway::{GatewayService, TokenCaller};
use crate::domain::InstanceState;
use crate::ports::{ForeignSyncWork, UnitOfWork};
use lake_catalog::application::foreign::{ForeignReach, reach_of};
use lake_catalog::application::foreign_listing::{ListingContext, apply_listing};
use lake_catalog::application::resolve;
use lake_catalog::domain::foreign::{
    RemoteSchema, SYNC_LEASE_SECS, column_names, is_foreign_table,
};
use lake_catalog::domain::{Catalog, ObjectSpec, TableFullName};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Tenant;

/// Most table names one `foreign-tables` call may ask about.
pub const MAX_FOREIGN_TABLES: usize = 200;
/// Most listings one claim hands out.
pub const MAX_CLAIM: usize = 10;
/// Longest listing error kept.
const MAX_ERROR_LEN: usize = 2000;

/// A foreign catalog's connection, as the data plane needs it to attach
/// the remote database (never a secret).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignConnection {
    pub catalog: String,
    /// None for a database instance's catalog.
    pub connection_id: Option<Uuid>,
    /// A database instance's catalog (ADR-032 part 3): the data plane reads
    /// the instance's database with a login it issues itself.
    pub instance_id: Option<Uuid>,
    pub connection_type: String,
    pub options: BTreeMap<String, String>,
    pub database: String,
}

/// One table of a foreign catalog a statement names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignTable {
    /// `catalog.schema.table`, as asked.
    pub full_name: String,
    pub catalog: String,
    pub table_id: Uuid,
    /// The cached columns, in order.
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignReads {
    pub connections: Vec<ForeignConnection>,
    pub tables: Vec<ForeignTable>,
}

/// A listing a gateway reports: the remote schemas, or why it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignReport {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub catalog_id: Uuid,
    pub result: Result<Vec<RemoteSchema>, String>,
}

/// A database instance's catalog is read only while its database takes
/// connections.
async fn ensure_available(
    uow: &mut dyn UnitOfWork,
    instance: Uuid,
    catalog: &str,
) -> AppResult<()> {
    let state = uow.oltp().instance(instance).await?.map(|i| i.state);
    match state {
        Some(InstanceState::Available) => Ok(()),
        Some(other) => Err(AppError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: catalog {catalog} mirrors a database instance that is {}; start it first",
            other.as_str()
        ))),
        None => Err(AppError::not_found(Missing::Catalog, catalog)),
    }
}

impl GatewayService {
    /// The foreign tables among `names` (`catalog.schema.table`) and their
    /// catalogs' connections. Names in other catalogs are left out.
    pub async fn foreign_tables(
        &self,
        caller: TokenCaller,
        names: &[String],
    ) -> AppResult<ForeignReads> {
        if names.len() > MAX_FOREIGN_TABLES {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: a statement names at most {MAX_FOREIGN_TABLES} tables"
            )));
        }
        let mut uow = self.core.begin(caller.tenant).await?;
        self.principal(uow.as_mut(), &caller).await?;
        let mut reads = ForeignReads::default();
        let mut foreign: BTreeMap<String, bool> = BTreeMap::new();
        for name in names {
            let n = TableFullName::parse(name)?;
            let catalog = n.catalog.as_str();
            if !self
                .is_foreign(uow.as_mut(), catalog, &mut foreign, &mut reads)
                .await?
            {
                continue;
            }
            let found = resolve::table(
                uow.as_mut(),
                catalog,
                n.schema.as_str(),
                n.table.as_str(),
                false,
            )
            .await;
            let (_, _, t) = match found {
                Ok(t) if is_foreign_table(&t.2) => t,
                Ok(_) | Err(AppError::NotFound(..)) => {
                    return Err(AppError::not_found(Missing::Table, name));
                }
                Err(e) => return Err(e),
            };
            reads.tables.push(ForeignTable {
                full_name: name.clone(),
                catalog: catalog.to_string(),
                table_id: t.id,
                columns: column_names(t.metadata.as_ref()),
            });
        }
        Ok(reads)
    }

    /// Whether `catalog` is foreign (cached per call); records its
    /// connection the first time. A missing catalog is not foreign here:
    /// the statement fails on it as before.
    async fn is_foreign(
        &self,
        uow: &mut dyn UnitOfWork,
        catalog: &str,
        seen: &mut BTreeMap<String, bool>,
        reads: &mut ForeignReads,
    ) -> AppResult<bool> {
        if let Some(known) = seen.get(catalog) {
            return Ok(*known);
        }
        let c = match resolve::catalog(uow, catalog).await {
            Ok(c) => c,
            Err(AppError::NotFound(..)) => {
                seen.insert(catalog.to_string(), false);
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        let found = reach_of(uow, &c).await?;
        let (Some(reach), Some(source)) = (found, c.foreign.as_ref()) else {
            seen.insert(catalog.to_string(), false);
            return Ok(false);
        };
        let (connection_id, instance_id, options) = match &reach {
            ForeignReach::Connection { conn, .. } => {
                let ObjectSpec::Connection { options, .. } = &conn.spec else {
                    return Err(AppError::internal("a connection without a connection spec"));
                };
                (Some(conn.id), None, options.clone())
            }
            ForeignReach::DatabaseInstance { id } => {
                ensure_available(uow, *id, catalog).await?;
                (None, Some(*id), BTreeMap::new())
            }
        };
        reads.connections.push(ForeignConnection {
            catalog: catalog.to_string(),
            connection_id,
            instance_id,
            connection_type: reach.kind().to_string(),
            options,
            database: source.database.clone(),
        });
        seen.insert(catalog.to_string(), true);
        Ok(true)
    }

    /// Pending listings for a gateway (of `account` when it serves one).
    pub async fn claim_foreign(&self, account: Option<Uuid>) -> AppResult<Vec<ForeignSyncWork>> {
        self.core
            .deps
            .foreign_sync
            .claim(account, MAX_CLAIM, Duration::seconds(SYNC_LEASE_SECS))
            .await
    }

    /// A listing a gateway ran: applied to the cached rows, or its error
    /// kept (the cached rows stay). Either way the request is done.
    pub async fn apply_foreign(&self, report: ForeignReport) -> AppResult<()> {
        let tenant = Tenant {
            account_id: report.account_id,
            workspace_id: report.workspace_id,
        };
        let mut uow = self.core.begin(tenant).await?;
        let Some(name) = uow
            .foreign()
            .foreign_catalog_name(report.catalog_id)
            .await?
        else {
            return Err(AppError::not_found(Missing::Catalog, report.catalog_id));
        };
        let c = resolve::catalog(uow.as_mut(), &name).await?;
        self.record_listing(uow.as_mut(), &c, report.result).await?;
        self.core.commit(uow, tenant).await
    }

    async fn record_listing(
        &self,
        uow: &mut dyn UnitOfWork,
        c: &Catalog,
        result: Result<Vec<RemoteSchema>, String>,
    ) -> AppResult<()> {
        let now = self.core.now();
        let error = match result {
            Ok(listing) => {
                let ctx = ListingContext {
                    now,
                    ids: self.core.deps.ids.as_ref(),
                };
                let ops = apply_listing(uow, c, listing, &ctx).await?;
                uow.outbox().enqueue(&ops).await?;
                None
            }
            Err(error) => {
                let error: String = error.chars().take(MAX_ERROR_LEN).collect();
                tracing::info!(catalog = %c.id, %error, "foreign catalog listing failed");
                Some(error)
            }
        };
        uow.foreign().finish_sync(c.id, now, error.as_deref()).await
    }
}
