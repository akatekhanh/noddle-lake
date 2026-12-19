//! Foreign catalogs (ADR-032, AC-FED-01): createCatalog with
//! connection_name, the on-demand listing of the remote database and the
//! read-only rule.
//!
//! - Creating one needs CREATE CATALOG on the metastore and CREATE FOREIGN
//!   CATALOG on a POSTGRESQL or MYSQL connection; the catalog keeps the
//!   connection and `options.database`, never a secret.
//! - The control plane never connects to the remote database. Listing
//!   schemas or tables of a foreign catalog whose cached listing is stale
//!   asks for a new one (a sync request row); the data plane's query
//!   gateway claims it through its channel, lists the database with the
//!   connection's secret from its own store and reports schemas, tables and
//!   column types back (`foreign_listing`). Mirrored schemas and tables are
//!   ordinary rows owned by the catalog's owner, so grants, READ METADATA,
//!   row filters and column masks work as for managed tables.
//! - Everything that writes is refused (READ_ONLY); a foreign table is read
//!   only through a SQL warehouse (read_table), never through Iceberg REST or
//!   storage credentials.

use lake_kernel::application::{AppError, AppResult, Guard};
use lake_kernel::domain::tuple::user;
use lake_kernel::domain::{AuthzKind, Name, Principal, RelationTuple, TupleOp};

use super::access::{self, Target};
use super::catalogs::{CatalogService, CreateCatalog};
use super::objects::resolve_object;
use super::resolve;
use crate::domain::foreign::{
    self, ForeignOrigin, ForeignSource, Freshness, NOT_A_LAKE_TABLE, READ_ONLY,
    connection_type_name, freshness, supports_foreign_catalog,
};
use crate::domain::metric_view::{METRIC_VIEW_TYPE, NOT_A_DATA_TABLE};
use crate::domain::securable::Audit;
use crate::domain::{
    AccessPath, Catalog, IsolationMode, ObjectSpec, SecurableKind, Table, UcObject,
};
use crate::ports::{CatalogUnitOfWork, SyncRequest};

/// The x-authz entry createCatalog adds for a foreign catalog.
pub const CREATE_FOREIGN_CHECK: &str = "check connection CREATE FOREIGN CATALOG";

/// Refuse a write into a foreign catalog.
pub fn ensure_writable(c: &Catalog) -> AppResult<()> {
    if foreign::is_foreign(c) {
        return Err(AppError::PermissionDenied(READ_ONLY.into()));
    }
    Ok(())
}

/// Refuse a write to a mirrored table.
pub fn ensure_writable_table(t: &Table) -> AppResult<()> {
    if foreign::is_foreign_table(t) {
        return Err(AppError::PermissionDenied(READ_ONLY.into()));
    }
    ensure_not_metric_view(t)
}

/// Refuse a table operation on a metric view (business-spec metric_views:
/// it holds a definition, no data files).
pub fn ensure_not_metric_view(t: &Table) -> AppResult<()> {
    if t.table_type == METRIC_VIEW_TYPE {
        return Err(AppError::invalid(NOT_A_DATA_TABLE));
    }
    Ok(())
}

/// Refuse Iceberg REST and storage credentials for a mirrored table.
pub fn ensure_lake_table(t: &Table) -> AppResult<()> {
    if foreign::is_foreign_table(t) {
        return Err(AppError::invalid(NOT_A_LAKE_TABLE));
    }
    ensure_not_metric_view(t)
}

/// A connection that can back a foreign catalog, with its type and options.
fn foreign_connection(
    conn: &UcObject,
) -> AppResult<(&'static str, &std::collections::BTreeMap<String, String>)> {
    let ObjectSpec::Connection {
        connection_type,
        options,
    } = &conn.spec
    else {
        return Err(AppError::internal("a connection without a connection spec"));
    };
    if !supports_foreign_catalog(*connection_type) {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: connection {} is a {} connection; a foreign catalog needs a POSTGRESQL or MYSQL one",
            conn.name,
            connection_type_name(*connection_type)
        )));
    }
    Ok((connection_type_name(*connection_type), options))
}

/// The scanner a database instance's catalog is read with.
pub const INSTANCE_CONNECTION_TYPE: &str = "POSTGRESQL";

/// How the data plane reaches a foreign catalog's database.
#[derive(Clone, Debug)]
pub enum ForeignReach {
    /// Through a connection, with its type name.
    Connection {
        conn: Box<UcObject>,
        kind: &'static str,
    },
    /// A database instance's own database (ADR-032 part 3).
    DatabaseInstance { id: uuid::Uuid },
}

impl ForeignReach {
    /// data_source_format of the catalog's tables, the scanner's type.
    pub fn kind(&self) -> &'static str {
        match self {
            ForeignReach::Connection { kind, .. } => kind,
            ForeignReach::DatabaseInstance { .. } => INSTANCE_CONNECTION_TYPE,
        }
    }
}

/// The sync request for a foreign catalog reached through `reach`, asked
/// from `workspace` (the listing lands in its tenant).
pub fn sync_request(
    c: &Catalog,
    reach: &ForeignReach,
    workspace: uuid::Uuid,
    at: chrono::DateTime<chrono::Utc>,
) -> AppResult<SyncRequest> {
    let database = c
        .foreign
        .as_ref()
        .map(|f| f.database.clone())
        .ok_or_else(|| AppError::internal("not a foreign catalog"))?;
    let (connection_id, instance_id, options) = match reach {
        ForeignReach::Connection { conn, .. } => {
            let (_, options) = foreign_connection(conn)?;
            (Some(conn.id), None, options.clone())
        }
        ForeignReach::DatabaseInstance { id } => (None, Some(*id), Default::default()),
    };
    Ok(SyncRequest {
        catalog_id: c.id,
        workspace_id: workspace,
        connection_id,
        instance_id,
        connection_type: reach.kind().to_string(),
        options,
        database,
        at,
    })
}

impl CatalogService {
    /// createCatalog with connection_name: CREATE CATALOG on the metastore,
    /// then CREATE FOREIGN CATALOG on the connection. The first listing is
    /// asked for at once.
    pub(super) async fn create_foreign(
        &self,
        g: &Guard<'_>,
        p: &Principal,
        name: Name,
        req: CreateCatalog,
    ) -> AppResult<Catalog> {
        let connection_name = req.connection_name.clone().unwrap_or_default();
        let database = foreign::check_options(&req.options)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let create = AccessPath::Create(SecurableKind::Catalog);
        access::require(g, create, Target::of(SecurableKind::Metastore, ms.id)).await?;
        let (conn, _) =
            resolve_object(uow.as_mut(), SecurableKind::Connection, &connection_name).await?;
        foreign_connection(&conn)?;
        g.check(CREATE_FOREIGN_CHECK, AuthzKind::Connection, conn.id)
            .await?;
        let id = self.core.new_id();
        let now = self.core.now();
        let catalog = Catalog {
            id,
            metastore_id: ms.id,
            name: name.to_string(),
            comment: req.comment,
            properties: req.properties,
            // No managed storage: the data stays in the remote database.
            storage_root: String::new(),
            isolation_mode: IsolationMode::Open,
            owner_subject: Some(user(&p.name)),
            foreign: Some(ForeignSource {
                origin: ForeignOrigin::Connection {
                    id: conn.id,
                    name: conn.name.clone(),
                },
                database,
            }),
            audit: Audit::new(&p.name, now),
        };
        uow.catalogs().insert_catalog(&catalog).await?;
        let reach = ForeignReach::Connection {
            kind: foreign_connection(&conn)?.0,
            conn: Box::new(conn),
        };
        let request = sync_request(&catalog, &reach, p.tenant.workspace_id, now)?;
        uow.foreign().request_sync(&request).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::parent(
                    AuthzKind::Catalog,
                    id,
                    AuthzKind::Metastore,
                    ms.id,
                )),
                TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Catalog, id)),
            ])
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(catalog)
    }

    /// Before listing a foreign catalog's schemas or tables (operation
    /// `op`): ask the data plane for a new listing when the cached one is
    /// stale. None for a catalog that is not foreign. The caller's own
    /// checks are the listing's; the request only passes the workspace
    /// gate, and at most one is pending per catalog.
    pub async fn refresh_foreign(
        &self,
        p: &Principal,
        op: &'static str,
        catalog: &str,
    ) -> AppResult<Option<Freshness>> {
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), catalog).await?;
        if c.foreign.is_none() {
            return Ok(None);
        }
        let state = uow.foreign().sync_state(c.id).await?;
        let now = self.core.now();
        let found = freshness(state.as_ref(), now);
        let Freshness::Stale { listed_before } = found else {
            return Ok(Some(found));
        };
        // The workspace gate (AC-WS-01) before anything is written.
        self.core.guard(op, p).await?;
        let reach = reach_of(uow.as_mut(), &c)
            .await?
            .ok_or_else(|| AppError::internal("not a foreign catalog"))?;
        let request = sync_request(&c, &reach, p.tenant.workspace_id, now)?;
        uow.foreign().request_sync(&request).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(Some(Freshness::Pending { listed_before }))
    }

    /// Whether a foreign catalog has been listed at least once (with or
    /// without an error), for callers waiting on the first listing.
    pub async fn foreign_listed(&self, p: &Principal, catalog: &str) -> AppResult<bool> {
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), catalog).await?;
        if c.foreign.is_none() {
            return Ok(true);
        }
        let state = uow.foreign().sync_state(c.id).await?;
        Ok(state.is_some_and(|s| s.synced_at.is_some()))
    }
}

/// How the data plane reaches a foreign catalog in `uow`: its connection
/// (with type name and non-secret options) or its database instance. None
/// for a catalog that is not foreign.
pub async fn reach_of(
    uow: &mut dyn CatalogUnitOfWork,
    c: &Catalog,
) -> AppResult<Option<ForeignReach>> {
    let Some(source) = &c.foreign else {
        return Ok(None);
    };
    match &source.origin {
        ForeignOrigin::Connection { name, .. } => {
            let (conn, _) = resolve_object(uow, SecurableKind::Connection, name).await?;
            let (kind, _) = foreign_connection(&conn)?;
            Ok(Some(ForeignReach::Connection {
                conn: Box::new(conn),
                kind,
            }))
        }
        ForeignOrigin::DatabaseInstance { id } => {
            Ok(Some(ForeignReach::DatabaseInstance { id: *id }))
        }
    }
}
