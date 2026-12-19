//! Iceberg REST catalog use cases (ADR-021 default: built in the metastore).
//! A catalog is an Iceberg warehouse, a schema is a single-level namespace.

mod comments;
mod commit;
mod tables;

use std::collections::BTreeMap;
use std::sync::Arc;

use iceberg::spec::{SortOrder, TableMetadata, UnboundPartitionSpec};
use iceberg::{TableRequirement, TableUpdate};

pub use comments::{MAX_COMMENT, UpdateTable, comment_change};
pub use commit::Committed;

use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::Principal;

use super::access::{self, Target};
use super::catalogs::{CatalogService, CreateSchema, SchemasPage, Surface, TablesPage};
use super::{Core, resolve};
use crate::domain::{AccessPath, Schema, SecurableKind, Table};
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
        let target = Target::of(SecurableKind::Catalog, c.id);
        access::require(&g, AccessPath::UseContainer, target).await?;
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
        let req = SchemasPage {
            op: "icebergListNamespaces",
            surface: Surface::IcebergRest,
            catalog,
            page,
        };
        self.catalogs.schemas_page(p, req).await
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
        // Iceberg REST keeps usage on the namespace (read_table), unlike
        // getSchema's READ METADATA.
        let target = Target::of(SecurableKind::Schema, s.id);
        access::require(&g, AccessPath::UseContainer, target).await?;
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
            surface: Surface::IcebergRest,
            catalog,
            schema: &ns,
            page,
            server_max: MAX_PAGE,
        };
        self.catalogs.tables_page(p, req).await
    }
}

/// The application error of an iceberg-rust error: commit conflicts are
/// 409, invalid metadata 400, a missing table 404.
pub(crate) fn iceberg_error(e: iceberg::Error) -> AppError {
    match e.kind() {
        iceberg::ErrorKind::CatalogCommitConflicts => AppError::CommitConflict(e.to_string()),
        iceberg::ErrorKind::TableNotFound => AppError::NotFound(Missing::Table, e.to_string()),
        iceberg::ErrorKind::DataInvalid
        | iceberg::ErrorKind::FeatureUnsupported
        | iceberg::ErrorKind::PreconditionFailed => AppError::InvalidParameter(e.to_string()),
        _ => AppError::Internal(e.into()),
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
