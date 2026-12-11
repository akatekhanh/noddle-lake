//! Iceberg table lifecycle: create (optionally staged), load with vended
//! credentials, existence, drop.

use iceberg::MetadataLocation;
use iceberg::TableCreation;
use iceberg::spec::{FormatVersion, TableMetadata, TableMetadataBuilder};

use super::{CreateTable, IcebergService, LoadedTable, NamespacePath, TablePath, namespace_name};
use crate::application::{AppError, AppResult, policies, resolve, subjects};
use crate::domain::securable::Audit;
use crate::domain::{
    AuthzKind, Catalog, Name, Principal, RelationTuple, Schema, SecurableKind, Table, TableState,
    TupleOp,
};
use crate::ports::{Access, CredentialRequest, UnitOfWork, VendedCredential};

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
    Ok(TableMetadataBuilder::from_table_creation(creation)?
        .build()?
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
        };
        self.core.deps.vendor.vend(&req).await
    }

    /// Drop an abandoned stage-create of the same name; refuse a live table.
    async fn clear_name(
        uow: &mut dyn UnitOfWork,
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
        metadata: &TableMetadata,
        staged: bool,
    ) -> AppResult<Option<String>> {
        if staged {
            return Ok(None);
        }
        let location = MetadataLocation::try_new_with_metadata(metadata)?.to_string();
        let body = serde_json::to_vec(metadata).map_err(anyhow::Error::from)?;
        self.core.deps.metadata.write(&location, body).await?;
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
        let name = Name::parse(&req.name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) = resolve::schema(uow.as_mut(), &path.catalog, &ns).await?;
        g.check("check schema CREATE TABLE", AuthzKind::Schema, s.id)
            .await?;
        g.check(
            "check schema EXTERNAL USE SCHEMA when external",
            AuthzKind::Schema,
            s.id,
        )
        .await?;
        let mut ops = Self::clear_name(uow.as_mut(), &s, &name).await?;
        let mut table = self.new_table(p, (&c, &s), &name, &req);
        let metadata = initial_metadata(&name, &table.storage_location, &req)?;
        table.metadata_location = self
            .first_metadata_file(&metadata, req.stage_create)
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
        g.check("check table SELECT", AuthzKind::Table, t.id)
            .await?;
        g.check(
            "check schema EXTERNAL USE SCHEMA when external",
            AuthzKind::Schema,
            s.id,
        )
        .await?;
        let writable = g
            .filter_one("filter table MODIFY", AuthzKind::Table, t.id)
            .await?;
        // Metadata and credentials alike stay with callers no policy restricts.
        let mut uow = self.core.begin(p.tenant).await?;
        policies::storage_gate(uow.as_mut(), p, t.id).await?;
        drop(uow);
        let metadata = parse_metadata(&t)?;
        let access = if writable {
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
        g.check("check table SELECT", AuthzKind::Table, t.id).await
    }

    /// Drops the table's catalog entry, grants and tuples. Data files are not
    /// purged yet (known gap).
    pub async fn drop_table(&self, p: &Principal, path: &TablePath) -> AppResult<()> {
        let g = self.core.guard("icebergDropTable", p).await?;
        let ns = namespace_name(&path.namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(uow.as_mut(), &path.catalog, &ns, &path.table, true).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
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
async fn drop_ops(uow: &mut dyn UnitOfWork, t: &Table) -> AppResult<Vec<TupleOp>> {
    let grants = uow.grants().remove_all(SecurableKind::Table, t.id).await?;
    let table_object = crate::domain::tuple::object(AuthzKind::Table, t.id);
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
        let Ok(privilege) = crate::domain::Privilege::parse(&gr.privilege) else {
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
