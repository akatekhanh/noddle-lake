//! Iceberg REST catalog use cases (ADR-021 default: built in the metastore).
//! A catalog is an Iceberg warehouse, a schema is a single-level namespace.

mod commit;
mod tables;

use std::collections::BTreeMap;
use std::sync::Arc;

use iceberg::spec::{SortOrder, TableMetadata, UnboundPartitionSpec};
use iceberg::{TableRequirement, TableUpdate};

pub use commit::Committed;

use super::catalogs::{CatalogService, CreateSchema, PageRequest, TablesPage};
use super::{AppError, AppResult, Core, resolve};
use crate::domain::{AuthzKind, Principal, Schema, Table};
use crate::ports::VendedCredential;

pub const MAX_PAGE: usize = 1000;

/// What `GET v1/config` returns: the path prefix for the warehouse.
#[derive(Clone, Debug)]
pub struct WarehouseConfig {
    pub prefix: String,
}

#[derive(Clone, Debug)]
pub struct CreateTable {
    pub name: String,
    pub location: Option<String>,
    pub schema: iceberg::spec::Schema,
    pub partition_spec: Option<UnboundPartitionSpec>,
    pub write_order: Option<SortOrder>,
    pub stage_create: bool,
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct LoadedTable {
    /// None for a staged create.
    pub metadata_location: Option<String>,
    pub metadata: TableMetadata,
    /// Present when the caller asked for vended credentials.
    pub credential: Option<VendedCredential>,
    pub location: String,
}

/// A namespace of a catalog, as Iceberg REST paths name it.
#[derive(Clone, Debug)]
pub struct NamespacePath {
    pub catalog: String,
    pub namespace: String,
}

/// A table of a namespace, as Iceberg REST paths name it.
#[derive(Clone, Debug)]
pub struct TablePath {
    pub catalog: String,
    pub namespace: String,
    pub table: String,
}

/// One table's requirements and updates in a commit.
#[derive(Clone, Debug)]
pub struct TableChange {
    pub namespace: String,
    pub table: String,
    pub requirements: Vec<TableRequirement>,
    pub updates: Vec<TableUpdate>,
}

#[derive(Clone)]
pub struct IcebergService {
    core: Arc<Core>,
    catalogs: CatalogService,
}

impl IcebergService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        IcebergService {
            catalogs: CatalogService::new(core.clone()),
            core,
        }
    }

    pub async fn config(
        &self,
        p: &Principal,
        warehouse: Option<&str>,
    ) -> AppResult<WarehouseConfig> {
        let g = self.core.guard("icebergGetConfig", p).await?;
        let warehouse = warehouse
            .filter(|w| !w.is_empty())
            .ok_or_else(|| AppError::invalid("warehouse is required: pass the catalog name"))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let c = resolve::catalog(uow.as_mut(), warehouse).await?;
        g.check("check catalog USE CATALOG", AuthzKind::Catalog, c.id)
            .await?;
        Ok(WarehouseConfig {
            prefix: format!("catalogs/{}", c.name),
        })
    }

    /// Namespaces are single-level: a `parent` lists nothing.
    pub async fn list_namespaces(
        &self,
        p: &Principal,
        catalog: &str,
        parent: Option<&str>,
        page: PageRequest,
    ) -> AppResult<(Vec<Schema>, Option<String>)> {
        if parent.is_some_and(|x| !x.is_empty()) {
            self.core.guard("icebergListNamespaces", p).await?;
            return Ok((vec![], None));
        }
        self.catalogs
            .schemas_page(p, "icebergListNamespaces", catalog, page)
            .await
    }

    pub async fn create_namespace(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &[String],
        properties: BTreeMap<String, String>,
    ) -> AppResult<Schema> {
        let name = single_level(namespace)?;
        let comment = properties.get("comment").cloned();
        let req = CreateSchema {
            catalog_name: catalog.to_string(),
            name,
            comment,
            properties,
        };
        self.catalogs
            .create_schema_as(p, "icebergCreateNamespace", req)
            .await
    }

    pub async fn load_namespace(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
    ) -> AppResult<Schema> {
        self.namespace(p, "icebergLoadNamespace", catalog, namespace)
            .await
    }

    pub async fn namespace_exists(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
    ) -> AppResult<()> {
        self.namespace(p, "icebergNamespaceExists", catalog, namespace)
            .await
            .map(|_| ())
    }

    async fn namespace(
        &self,
        p: &Principal,
        op: &'static str,
        catalog: &str,
        namespace: &str,
    ) -> AppResult<Schema> {
        let g = self.core.guard(op, p).await?;
        let ns = namespace_name(namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s) = resolve::schema(uow.as_mut(), catalog, &ns).await?;
        g.check("check schema USE SCHEMA", AuthzKind::Schema, s.id)
            .await?;
        Ok(s)
    }

    pub async fn list_tables(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<Table>, Option<String>)> {
        let ns = namespace_name(namespace)?;
        let req = TablesPage {
            op: "icebergListTables",
            catalog,
            schema: &ns,
            page,
            server_max: MAX_PAGE,
        };
        self.catalogs.tables_page(p, req).await
    }
}

/// A namespace from a path segment; levels are joined by the unit separator.
pub fn namespace_name(raw: &str) -> AppResult<String> {
    let parts: Vec<String> = raw.split('\u{1f}').map(String::from).collect();
    single_level(&parts)
}

fn single_level(parts: &[String]) -> AppResult<String> {
    match parts {
        [one] if !one.is_empty() => Ok(one.clone()),
        _ => Err(AppError::invalid(
            "namespaces have exactly one level (catalog.schema)",
        )),
    }
}
