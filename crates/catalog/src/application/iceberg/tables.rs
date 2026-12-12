//! Iceberg table lifecycle: create (optionally staged), load with vended
//! credentials, existence, drop.

use iceberg::MetadataLocation;
use iceberg::TableCreation;
use iceberg::spec::{FormatVersion, TableMetadata, TableMetadataBuilder};

use lake_kernel::application::{AppError, AppResult, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Name, Principal, RelationTuple, TupleOp};

use super::{
    CreateTable, IcebergService, LoadedTable, NamespacePath, TablePath, iceberg_error,
    namespace_name,
};
use crate::application::access::{self, Target};
use crate::application::{foreign, resolve, system};
use crate::domain::securable::Audit;
use crate::domain::{AccessPath, Catalog, Privilege, Schema, SecurableKind, Table, TableState};
use crate::ports::{Access, CatalogUnitOfWork, CredentialRequest, VendedCredential};

pub(super) fn parse_metadata(t: &Table) -> AppResult<TableMetadata> {
    let v = t
        .metadata
        .clone()
        .ok_or_else(|| AppError::internal(format!("table {} has no metadata", t.id)))?;
    serde_json::from_value(v)
        .map_err(|e| AppError::internal(format!("stored metadata of {} is unreadable: {e}", t.id)))
}

/// Iceberg reserves format-version as a property; clients send it there.
fn format_version(
    properties: &mut std::collections::BTreeMap<String, String>,
) -> AppResult<FormatVersion> {
    match properties.remove("format-version").as_deref() {
        None | Some("2") => Ok(FormatVersion::V2),
        Some("1") => Ok(FormatVersion::V1),
        Some("3") => Ok(FormatVersion::V3),
        Some(other) => Err(AppError::invalid(format!(
            "unsupported format-version {other}"
        ))),
    }
}

/// The first metadata of a new managed table at `location`.
fn initial_metadata(name: &Name, location: &str, req: &CreateTable) -> AppResult<TableMetadata> {
    if let Some(asked) = req.location.as_deref()
        && asked.trim_end_matches('/') != location
    {
        return Err(AppError::invalid(
            "only managed tables are supported; omit location (phase 1)",
        ));
    }
    let mut properties = req.properties.clone();
    let version = format_version(&mut properties)?;
    let creation = TableCreation::builder()
        .name(name.to_string())
        .location(location.to_string())
        .schema(req.schema.clone())
        .partition_spec_opt(req.partition_spec.clone())
        .sort_order_opt(req.write_order.clone())
        .properties(properties)
        .format_version(version)
        .build();
    Ok(TableMetadataBuilder::from_table_creation(creation)
        .map_err(iceberg_error)?
        .build()
        .map_err(iceberg_error)?
        .metadata)
}

/// The tuples a new table needs: its parent and its owner.
fn table_tuples(table: &Table, owner: &str) -> [TupleOp; 2] {
    [
        TupleOp::Write(RelationTuple::parent(
            AuthzKind::Table,
            table.id,
            AuthzKind::Schema,
            table.schema_id,
        )),
        TupleOp::Write(RelationTuple::owner(owner, AuthzKind::Table, table.id)),
    ]
}

impl IcebergService {
    async fn vend(
        &self,
        p: &Principal,
        table: &Table,
        access: Access,
    ) -> AppResult<VendedCredential> {
        let req = CredentialRequest {
            location: table.storage_location.clone(),
            access,
            principal: p.name.clone(),
            table_id: table.id,
            external: p.external,
            tenant: p.tenant,
        };
        self.core.deps.vendor.vend(&req).await
    }

    /// Drop an abandoned stage-create of the same name; refuse a live table.
    async fn clear_name(
        uow: &mut dyn CatalogUnitOfWork,
        schema: &Schema,
        name: &Name,
    ) -> AppResult<Vec<TupleOp>> {
        let Some(existing) = uow
            .tables()
            .table_by_name(schema.id, name.as_str(), true)
            .await?
        else {
            return Ok(vec![]);
        };
        if existing.state == TableState::Active {
            return Err(AppError::AlreadyExists(format!(
                "table {}.{}.{name} already exists",
                schema.catalog_name, schema.name
            )));
        }
        let ops = drop_ops(uow, &existing).await?;
        uow.tables().delete_table(existing.id).await?;
        Ok(ops)
    }

    /// Write the first metadata file unless the create is staged.
    async fn first_metadata_file(
        &self,
        tenant: lake_kernel::domain::Tenant,
        metadata: &TableMetadata,
        staged: bool,
    ) -> AppResult<Option<String>> {
        if staged {
            return Ok(None);
        }
        let location = MetadataLocation::try_new_with_metadata(metadata)
            .map_err(iceberg_error)?
            .to_string();
        let body = serde_json::to_vec(metadata).map_err(anyhow::Error::from)?;
        self.core
            .deps
            .metadata
            .write(tenant, &location, body)
            .await?;
        Ok(Some(location))
    }

    fn new_table(
        &self,
        p: &Principal,
        place: (&Catalog, &Schema),
        name: &Name,
        req: &CreateTable,
    ) -> Table {
        let (c, s) = place;
        let id = self.core.new_id();
        let staged = req.stage_create;
        Table {
            id,
            schema_id: s.id,
            catalog_id: c.id,
            catalog_name: c.name.clone(),
            schema_name: s.name.clone(),
            name: name.to_string(),
            table_type: "MANAGED".into(),
            data_source_format: "ICEBERG".into(),
            storage_location: self.core.layout.table_location(c.id, s.id, id),
            comment: req.properties.get("comment").cloned(),
            properties: req.properties.clone(),
            state: if staged {
                TableState::Staged
            } else {
                TableState::Active
            },
            metadata_location: None,
            metadata: None,
            version: if staged { 0 } else { 1 },
            audit: Audit::new(&p.name, self.core.now()),
        }
    }

    pub async fn create_table(
        &self,
        p: &Principal,
        path: &NamespacePath,
        req: CreateTable,
        vend: bool,
    ) -> AppResult<LoadedTable> {
        let g = self.core.guard("icebergCreateTable", p).await?;
        let ns = namespace_name(&path.namespace)?;
        system::ensure_writable(&path.catalog, p)?;
        let name = Name::parse(&req.name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) = resolve::schema(uow.as_mut(), &path.catalog, &ns).await?;
        foreign::ensure_writable(&c)?;
        let create = AccessPath::Create(SecurableKind::Table);
        access::require(&g, create, Target::of(SecurableKind::Schema, s.id)).await?;
        let mut ops = Self::clear_name(uow.as_mut(), &s, &name).await?;
        let mut table = self.new_table(p, (&c, &s), &name, &req);
        let metadata = initial_metadata(&name, &table.storage_location, &req)?;
        table.metadata_location = self
            .first_metadata_file(p.tenant, &metadata, req.stage_create)
            .await?;
        table.metadata = Some(serde_json::to_value(&metadata).map_err(anyhow::Error::from)?);
        uow.tables().insert_table(&table).await?;
        ops.extend(table_tuples(&table, &p.name));
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        // The creator owns the table, so it may write it.
        let credential = match vend {
            true => Some(self.vend(p, &table, Access::ReadWrite).await?),
            false => None,
        };
        Ok(LoadedTable {
            metadata_location: table.metadata_location,
            metadata,
            credential,
            location: table.storage_location,
        })
    }

    pub async fn load_table(
        &self,
        p: &Principal,
        path: &TablePath,
        vend: bool,
    ) -> AppResult<LoadedTable> {
        let g = self.core.guard("icebergLoadTable", p).await?;
        let ns = namespace_name(&path.namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s, t) =
            resolve::table(uow.as_mut(), &path.catalog, &ns, &path.table, false).await?;
        drop(uow);
        foreign::ensure_lake_table(&t)?;
        let read = AccessPath::ExternalEngineCredentials { write: false };
        let target = Target::within(SecurableKind::Table, t.id, s.id);
        let decision = access::require(&g, read, target).await?;
        let writable =
            access::visible_one(&g, AccessPath::WriteTable, SecurableKind::Table, t.id).await?;
        // Metadata and credentials alike stay with callers no policy restricts.
        let mut uow = self.core.begin(p.tenant).await?;
        access::credential_policies(uow.as_mut(), p, t.id, &decision).await?;
        drop(uow);
        let metadata = parse_metadata(&t)?;
        // Nobody but `system` gets write credentials for a system table.
        let access = if writable && system::ensure_writable(&path.catalog, p).is_ok() {
            Access::ReadWrite
        } else {
            Access::Read
        };
        let credential = match vend {
            true => Some(self.vend(p, &t, access).await?),
            false => None,
        };
        Ok(LoadedTable {
            metadata_location: t.metadata_location.clone(),
            metadata,
            credential,
            location: t.storage_location,
        })
    }

    pub async fn table_exists(&self, p: &Principal, path: &TablePath) -> AppResult<()> {
        let g = self.core.guard("icebergTableExists", p).await?;
        let ns = namespace_name(&path.namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) =
            resolve::table(uow.as_mut(), &path.catalog, &ns, &path.table, false).await?;
        // Iceberg clients only see tables they can read (SELECT), unlike
        // getTable (READ METADATA).
        let target = Target::of(SecurableKind::Table, t.id);
        access::require(&g, AccessPath::ReadTable, target)
            .await
            .map(drop)
    }

    /// Drops the table's catalog entry, grants and tuples. Data files are not
    /// purged yet (known gap).
    pub async fn drop_table(&self, p: &Principal, path: &TablePath) -> AppResult<()> {
        let g = self.core.guard("icebergDropTable", p).await?;
        let ns = namespace_name(&path.namespace)?;
        system::ensure_writable(&path.catalog, p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(uow.as_mut(), &path.catalog, &ns, &path.table, true).await?;
        foreign::ensure_writable_table(&t)?;
        access::require(
            &g,
            AccessPath::Manage,
            Target::of(SecurableKind::Table, t.id),
        )
        .await?;
        let ops = drop_ops(uow.as_mut(), &t).await?;
        uow.tables().delete_table(t.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}

/// Remove a table's grants and list the tuples that must go with it: each
/// grant's stored subject, and the owner as the user its tuple was written
/// for (RelationTuple::owner at create time).
async fn drop_ops(uow: &mut dyn CatalogUnitOfWork, t: &Table) -> AppResult<Vec<TupleOp>> {
    let grants = uow.grants().remove_all(SecurableKind::Table, t.id).await?;
    let table_object = object(AuthzKind::Table, t.id);
    let mut ops = vec![
        TupleOp::Delete(RelationTuple::parent(
            AuthzKind::Table,
            t.id,
            AuthzKind::Schema,
            t.schema_id,
        )),
        TupleOp::Delete(RelationTuple::owner(&t.audit.owner, AuthzKind::Table, t.id)),
    ];
    for (gr, stored) in grants {
        let Ok(privilege) = Privilege::parse(&gr.privilege) else {
            continue;
        };
        let subject = subjects::of_row(uow, &gr.principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            privilege.grant_relation(),
            table_object.clone(),
        )));
    }
    Ok(ops)
}

/// Tables another context creates or drops for a caller after making its
/// own checks (phase 10: vector indexes and feature tables are catalog
/// tables). No guard and no commit: the caller's unit of work commits the
/// row with its own, and enqueues the returned tuples.
impl IcebergService {
    /// Create a managed table owned by `p` in `uow`, writing its first
    /// metadata file; returns the table and the tuples it needs.
    pub async fn create_in(
        &self,
        uow: &mut dyn CatalogUnitOfWork,
        p: &Principal,
        place: (&Catalog, &Schema),
        mut req: CreateTable,
    ) -> AppResult<(Table, Vec<TupleOp>)> {
        system::ensure_writable(&place.0.name, p)?;
        foreign::ensure_writable(place.0)?;
        req.stage_create = false;
        let name = Name::parse(&req.name)?;
        let mut ops = Self::clear_name(uow, place.1, &name).await?;
        let mut table = self.new_table(p, place, &name, &req);
        let metadata = initial_metadata(&name, &table.storage_location, &req)?;
        table.metadata_location = self.first_metadata_file(p.tenant, &metadata, false).await?;
        table.metadata = Some(serde_json::to_value(&metadata).map_err(anyhow::Error::from)?);
        uow.tables().insert_table(&table).await?;
        ops.extend(table_tuples(&table, &p.name));
        Ok((table, ops))
    }

    /// Drop a table's catalog entry and grants in `uow`; returns the tuples
    /// to delete. Data files are not purged (as drop_table).
    pub async fn drop_in(uow: &mut dyn CatalogUnitOfWork, t: &Table) -> AppResult<Vec<TupleOp>> {
        let ops = drop_ops(uow, t).await?;
        uow.tables().delete_table(t.id).await?;
        Ok(ops)
    }
}
