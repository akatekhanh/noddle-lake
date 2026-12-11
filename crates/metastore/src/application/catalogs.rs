//! Catalogs, schemas and tables on the UC surface.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::paging::PageCursor;
use super::{AppError, AppResult, Core, Missing, resolve};
use crate::domain::securable::Audit;
use crate::domain::{
    AuthzKind, Catalog, IsolationMode, Metastore, Name, Principal, RelationTuple, Schema,
    SchemaFullName, Table, TableFullName, TupleOp,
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
}

#[derive(Clone, Debug, Default)]
pub struct CreateSchema {
    pub catalog_name: String,
    pub name: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct PageRequest {
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

/// One page of tables of a schema, as listTables and icebergListTables ask for it.
#[derive(Clone, Debug)]
pub(super) struct TablesPage<'a> {
    pub op: &'static str,
    pub catalog: &'a str,
    pub schema: &'a str,
    pub page: PageRequest,
    pub server_max: usize,
}

#[derive(Clone)]
pub struct CatalogService {
    core: Arc<Core>,
}

impl CatalogService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        CatalogService { core }
    }

    pub async fn metastore_summary(&self, p: &Principal) -> AppResult<Metastore> {
        self.core
            .guard("getMetastoreSummary", p)
            .await?
            .authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        resolve::metastore(uow.as_mut()).await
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
            let ok = g
                .filter("filter catalog BROWSE", AuthzKind::Catalog, &ids)
                .await?;
            cur.absorb(batch, ok, n, |c| c.name.clone());
        }
        Ok(cur.finish())
    }

    pub async fn create_catalog(&self, p: &Principal, req: CreateCatalog) -> AppResult<Catalog> {
        let g = self.core.guard("createCatalog", p).await?;
        let name = Name::parse(&req.name)?;
        if req.storage_root.is_some() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: storage_root is not supported; catalogs use managed storage (phase 1)",
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        g.check(
            "check metastore CREATE CATALOG",
            AuthzKind::Metastore,
            ms.id,
        )
        .await?;
        let id = self.core.deps.ids.new_id();
        let catalog = Catalog {
            id,
            metastore_id: ms.id,
            name: name.to_string(),
            comment: req.comment,
            properties: req.properties,
            storage_root: self.core.layout.catalog_root(id),
            isolation_mode: IsolationMode::Open,
            // RelationTuple::owner below writes the creator as a user.
            owner_subject: Some(crate::domain::tuple::user(&p.name)),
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
        if !g
            .allowed("check catalog BROWSE", AuthzKind::Catalog, c.id)
            .await?
        {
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
        self.schemas_page(p, "listSchemas", catalog_name, page)
            .await
    }

    /// Shared by listSchemas and icebergListNamespaces (same declared checks).
    pub(super) async fn schemas_page(
        &self,
        p: &Principal,
        op: &'static str,
        catalog_name: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<Schema>, Option<String>)> {
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), catalog_name).await?;
        g.check("check catalog USE CATALOG", AuthzKind::Catalog, c.id)
            .await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_SCHEMAS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.catalogs().list_schemas(c.id, cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|s| s.id).collect();
            let ok = g
                .filter("filter schema USE SCHEMA", AuthzKind::Schema, &ids)
                .await?;
            cur.absorb(batch, ok, n, |s| s.name.clone());
        }
        Ok(cur.finish())
    }

    /// One schema; visible exactly when listSchemas would list it (USE
    /// SCHEMA, which requires USE CATALOG on the catalog).
    pub async fn get_schema(&self, p: &Principal, full_name: &str) -> AppResult<Schema> {
        let g = self.core.guard("getSchema", p).await?;
        let n = SchemaFullName::parse(full_name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s) = resolve::schema(uow.as_mut(), n.catalog.as_str(), n.schema.as_str()).await?;
        g.check("check schema USE SCHEMA", AuthzKind::Schema, s.id)
            .await?;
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
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), &req.catalog_name).await?;
        g.check("check catalog CREATE SCHEMA", AuthzKind::Catalog, c.id)
            .await?;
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
            catalog: catalog_name,
            schema: schema_name,
            page,
            server_max: MAX_TABLES,
        };
        self.tables_page(p, req).await
    }

    /// Shared by listTables and icebergListTables (same declared checks).
    pub(super) async fn tables_page(
        &self,
        p: &Principal,
        req: TablesPage<'_>,
    ) -> AppResult<(Vec<Table>, Option<String>)> {
        let TablesPage {
            op,
            catalog,
            schema,
            page,
            server_max,
        } = req;
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s) = resolve::schema(uow.as_mut(), catalog, schema).await?;
        g.check("check schema USE SCHEMA", AuthzKind::Schema, s.id)
            .await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            server_max,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.tables().list_tables(s.id, cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|t| t.id).collect();
            let ok = g
                .filter("filter table SELECT", AuthzKind::Table, &ids)
                .await?;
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
        g.check("check table SELECT", AuthzKind::Table, t.id)
            .await?;
        Ok(t)
    }
}
