//! Catalogs, schemas and tables on the UC surface.

use std::collections::BTreeMap;
use std::sync::Arc;

use lake_kernel::application::{AppError, AppResult, Missing, PageCursor, PageRequest};
use lake_kernel::domain::tuple::user;
use lake_kernel::domain::{AuthzKind, Name, Principal, RelationTuple, TupleOp};

use super::access::{self, Target};
use super::{Core, resolve};
use crate::domain::securable::Audit;
use crate::domain::system;
use crate::domain::{
    AccessPath, Catalog, IsolationMode, Metastore, Schema, SchemaFullName, SecurableKind, Table,
    TableFullName,
};

pub const MAX_CATALOGS: usize = 1000;
pub const MAX_SCHEMAS: usize = 1000;
pub const MAX_TABLES: usize = 50;

#[derive(Clone, Debug, Default)]
pub struct CreateCatalog {
    pub name: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub storage_root: Option<String>,
    /// Federation (ADR-032): makes a foreign catalog over this POSTGRESQL
    /// or MYSQL connection.
    pub connection_name: Option<String>,
    /// Foreign catalogs only: `database`, the remote database to mirror.
    pub options: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct CreateSchema {
    pub catalog_name: String,
    pub name: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
}

/// The API surface a listing comes from. Unity Catalog browses metadata
/// (browse_metadata: BROWSE / READ METADATA, no usage on parents); Iceberg
/// REST keeps the read_table path (usage on the containers, SELECT on tables).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Surface {
    UnityCatalog,
    IcebergRest,
}

impl Surface {
    /// The path the listed container (catalog or schema) is checked by.
    fn container(self) -> AccessPath {
        match self {
            Surface::UnityCatalog => AccessPath::BrowseMetadata,
            Surface::IcebergRest => AccessPath::UseContainer,
        }
    }

    /// The path each listed schema is filtered by.
    fn schema_filter(self) -> AccessPath {
        self.container()
    }

    /// The path each listed table is filtered by.
    fn table_filter(self) -> AccessPath {
        match self {
            Surface::UnityCatalog => AccessPath::BrowseMetadata,
            Surface::IcebergRest => AccessPath::ReadTable,
        }
    }
}

/// One page of schemas of a catalog, as listSchemas and icebergListNamespaces ask for it.
#[derive(Clone, Debug)]
pub(super) struct SchemasPage<'a> {
    pub op: &'static str,
    pub surface: Surface,
    pub catalog: &'a str,
    pub page: PageRequest,
}

/// One page of tables of a schema, as listTables and icebergListTables ask for it.
#[derive(Clone, Debug)]
pub(super) struct TablesPage<'a> {
    pub op: &'static str,
    pub surface: Surface,
    pub catalog: &'a str,
    pub schema: &'a str,
    pub page: PageRequest,
    pub server_max: usize,
}

#[derive(Clone)]
pub struct CatalogService {
    pub(super) core: Arc<Core>,
}

impl CatalogService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        CatalogService { core }
    }

    pub async fn metastore_summary(&self, p: &Principal) -> AppResult<Metastore> {
        let g = self.core.guard("getMetastoreSummary", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let target = Target::of(SecurableKind::Metastore, ms.id);
        access::require(&g, AccessPath::BrowseMetadata, target).await?;
        Ok(ms)
    }

    pub async fn list_catalogs(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<Catalog>, Option<String>)> {
        let g = self.core.guard("listCatalogs", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_CATALOGS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.catalogs().list_catalogs(ms.id, cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|c| c.id).collect();
            let ok = access::visible(&g, AccessPath::BrowseMetadata, SecurableKind::Catalog, &ids)
                .await?;
            cur.absorb(batch, ok, n, |c| c.name.clone());
        }
        Ok(cur.finish())
    }

    pub async fn create_catalog(&self, p: &Principal, req: CreateCatalog) -> AppResult<Catalog> {
        let g = self.core.guard("createCatalog", p).await?;
        let name = Name::parse(&req.name)?;
        if system::is_reserved_catalog_name(name.as_str()) {
            // The system catalog always exists (bootstrap), so the name is taken.
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: the catalog name system is reserved for the system catalog".into(),
            ));
        }
        if req.storage_root.is_some() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: storage_root is not supported; catalogs use managed storage (phase 1)",
            ));
        }
        if req.connection_name.is_some() {
            return self.create_foreign(&g, p, name, req).await;
        }
        if !req.options.is_empty() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: options are for foreign catalogs; set connection_name too",
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let create = AccessPath::Create(SecurableKind::Catalog);
        access::require(&g, create, Target::of(SecurableKind::Metastore, ms.id)).await?;
        let id = self.core.deps.ids.new_id();
        let catalog = Catalog {
            id,
            metastore_id: ms.id,
            name: name.to_string(),
            comment: req.comment,
            properties: req.properties,
            storage_root: self.core.layout.catalog_root(p.tenant.account_id, id),
            isolation_mode: IsolationMode::Open,
            // RelationTuple::owner below writes the creator as a user.
            owner_subject: Some(user(&p.name)),
            foreign: None,
            audit: Audit::new(&p.name, self.core.deps.clock.now()),
        };
        uow.catalogs().insert_catalog(&catalog).await?;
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

    /// business-spec errors: a catalog the caller may not even browse is NOT_FOUND.
    pub async fn get_catalog(&self, p: &Principal, name: &str) -> AppResult<Catalog> {
        let g = self.core.guard("getCatalog", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), name).await?;
        let target = Target::of(SecurableKind::Catalog, c.id);
        if !access::permits(&g, AccessPath::BrowseMetadata, target).await? {
            return Err(AppError::not_found(Missing::Catalog, name));
        }
        Ok(c)
    }

    pub async fn list_schemas(
        &self,
        p: &Principal,
        catalog_name: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<Schema>, Option<String>)> {
        let req = SchemasPage {
            op: "listSchemas",
            surface: Surface::UnityCatalog,
            catalog: catalog_name,
            page,
        };
        self.schemas_page(p, req).await
    }

    /// Shared by listSchemas and icebergListNamespaces; the checks are the
    /// request's surface's.
    pub(super) async fn schemas_page(
        &self,
        p: &Principal,
        req: SchemasPage<'_>,
    ) -> AppResult<(Vec<Schema>, Option<String>)> {
        let SchemasPage {
            op,
            surface,
            catalog,
            page,
        } = req;
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), catalog).await?;
        let target = Target::of(SecurableKind::Catalog, c.id);
        access::require(&g, surface.container(), target).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_SCHEMAS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.catalogs().list_schemas(c.id, cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|s| s.id).collect();
            let ok =
                access::visible(&g, surface.schema_filter(), SecurableKind::Schema, &ids).await?;
            cur.absorb(batch, ok, n, |s| s.name.clone());
        }
        Ok(cur.finish())
    }

    /// One schema, by READ METADATA on it (browse_metadata: granted,
    /// inherited, implied by BROWSE on its catalog or by USE SCHEMA); no
    /// usage on the catalog is needed.
    pub async fn get_schema(&self, p: &Principal, full_name: &str) -> AppResult<Schema> {
        let g = self.core.guard("getSchema", p).await?;
        let n = SchemaFullName::parse(full_name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s) = resolve::schema(uow.as_mut(), n.catalog.as_str(), n.schema.as_str()).await?;
        let target = Target::of(SecurableKind::Schema, s.id);
        access::require(&g, AccessPath::BrowseMetadata, target).await?;
        Ok(s)
    }

    pub async fn create_schema(&self, p: &Principal, req: CreateSchema) -> AppResult<Schema> {
        self.create_schema_as(p, "createSchema", req).await
    }

    /// Shared by createSchema and icebergCreateNamespace (same declared check).
    pub(super) async fn create_schema_as(
        &self,
        p: &Principal,
        op: &'static str,
        req: CreateSchema,
    ) -> AppResult<Schema> {
        let g = self.core.guard(op, p).await?;
        let name = Name::parse(&req.name)?;
        super::system::ensure_writable(&req.catalog_name, p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), &req.catalog_name).await?;
        super::foreign::ensure_writable(&c)?;
        let create = AccessPath::Create(SecurableKind::Schema);
        access::require(&g, create, Target::of(SecurableKind::Catalog, c.id)).await?;
        let id = self.core.deps.ids.new_id();
        let schema = Schema {
            id,
            catalog_id: c.id,
            catalog_name: c.name.clone(),
            name: name.to_string(),
            comment: req.comment,
            properties: req.properties,
            audit: Audit::new(&p.name, self.core.deps.clock.now()),
        };
        uow.catalogs().insert_schema(&schema).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::parent(
                    AuthzKind::Schema,
                    id,
                    AuthzKind::Catalog,
                    c.id,
                )),
                TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Schema, id)),
            ])
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(schema)
    }

    pub async fn list_tables(
        &self,
        p: &Principal,
        catalog_name: &str,
        schema_name: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<Table>, Option<String>)> {
        let req = TablesPage {
            op: "listTables",
            surface: Surface::UnityCatalog,
            catalog: catalog_name,
            schema: schema_name,
            page,
            server_max: MAX_TABLES,
        };
        self.tables_page(p, req).await
    }

    /// Shared by listTables and icebergListTables; the checks are the
    /// request's surface's.
    pub(super) async fn tables_page(
        &self,
        p: &Principal,
        req: TablesPage<'_>,
    ) -> AppResult<(Vec<Table>, Option<String>)> {
        let TablesPage {
            op,
            surface,
            catalog,
            schema,
            page,
            server_max,
        } = req;
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s) = resolve::schema(uow.as_mut(), catalog, schema).await?;
        let target = Target::of(SecurableKind::Schema, s.id);
        access::require(&g, surface.container(), target).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            server_max,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.tables().list_tables(s.id, cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|t| t.id).collect();
            let ok =
                access::visible(&g, surface.table_filter(), SecurableKind::Table, &ids).await?;
            cur.absorb(batch, ok, n, |t| t.name.clone());
        }
        Ok(cur.finish())
    }

    pub async fn get_table(&self, p: &Principal, full_name: &str) -> AppResult<Table> {
        let g = self.core.guard("getTable", p).await?;
        let n = TableFullName::parse(full_name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(
            uow.as_mut(),
            n.catalog.as_str(),
            n.schema.as_str(),
            n.table.as_str(),
            false,
        )
        .await?;
        let target = Target::of(SecurableKind::Table, t.id);
        access::require(&g, AccessPath::BrowseMetadata, target).await?;
        Ok(t)
    }
}
