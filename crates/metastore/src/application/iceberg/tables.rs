//! Iceberg table lifecycle: create (optionally staged), load with vended
//! credentials, existence, drop.

use iceberg::MetadataLocation;
use iceberg::TableCreation;
use iceberg::spec::{FormatVersion, TableMetadata, TableMetadataBuilder};

use super::{CreateTable, IcebergService, LoadedTable, namespace_name};
use crate::application::{AppError, AppResult, resolve};
use crate::domain::securable::Audit;
use crate::domain::{
    AuthzKind, Name, Principal, RelationTuple, SecurableKind, Table, TableState, TupleOp,
};
use crate::ports::{Access, CredentialRequest, VendedCredential};

pub(super) fn parse_metadata(t: &Table) -> AppResult<TableMetadata> {
    let v = t
        .metadata
        .clone()
        .ok_or_else(|| AppError::internal(format!("table {} has no metadata", t.id)))?;
    serde_json::from_value(v)
        .map_err(|e| AppError::internal(format!("stored metadata of {} is unreadable: {e}", t.id)))
}

impl IcebergService {
    async fn vend(
        &self,
        p: &Principal,
        location: &str,
        access: Access,
    ) -> AppResult<VendedCredential> {
        let req = CredentialRequest {
            location: location.to_string(),
            access,
            principal: p.name.clone(),
        };
        self.core.deps.vendor.vend(&req).await
    }

    pub async fn create_table(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
        req: CreateTable,
        vend: bool,
    ) -> AppResult<LoadedTable> {
        let g = self.core.guard("icebergCreateTable", p)?;
        let ns = namespace_name(namespace)?;
        let name = Name::parse(&req.name)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) = resolve::schema(uow.as_mut(), catalog, &ns).await?;
        g.check("check schema CREATE TABLE", AuthzKind::Schema, s.id)
            .await?;
        g.check(
            "check schema EXTERNAL USE SCHEMA when external",
            AuthzKind::Schema,
            s.id,
        )
        .await?;

        let mut ops = Vec::new();
        if let Some(existing) = uow
            .tables()
            .table_by_name(s.id, name.as_str(), true)
            .await?
        {
            if existing.state == TableState::Active {
                return Err(AppError::AlreadyExists(format!(
                    "table {catalog}.{ns}.{name} already exists"
                )));
            }
            // An abandoned stage-create: replace it.
            ops.extend(drop_ops(uow.as_mut(), &existing).await?);
            uow.tables().delete_table(existing.id).await?;
        }

        let id = self.core.deps.ids.new_id();
        let location = self.core.layout.table_location(c.id, s.id, id);
        if let Some(asked) = req.location.as_deref()
            && asked.trim_end_matches('/') != location
        {
            return Err(AppError::invalid(
                "only managed tables are supported; omit location (phase 1)",
            ));
        }
        // Iceberg reserves format-version as a property; clients send it there.
        let mut properties = req.properties.clone();
        let format_version = match properties.remove("format-version").as_deref() {
            None | Some("2") => FormatVersion::V2,
            Some("1") => FormatVersion::V1,
            Some("3") => FormatVersion::V3,
            Some(other) => {
                return Err(AppError::invalid(format!(
                    "unsupported format-version {other}"
                )));
            }
        };
        let creation = TableCreation::builder()
            .name(name.to_string())
            .location(location.clone())
            .schema(req.schema)
            .partition_spec_opt(req.partition_spec)
            .sort_order_opt(req.write_order)
            .properties(properties)
            .format_version(format_version)
            .build();
        let metadata = TableMetadataBuilder::from_table_creation(creation)?
            .build()?
            .metadata;
        let metadata_location = if req.stage_create {
            None
        } else {
            let loc = MetadataLocation::try_new_with_metadata(&metadata)?.to_string();
            self.core
                .deps
                .metadata
                .write(
                    &loc,
                    serde_json::to_vec(&metadata).map_err(anyhow::Error::from)?,
                )
                .await?;
            Some(loc)
        };
        let now = self.core.deps.clock.now();
        let table = Table {
            id,
            schema_id: s.id,
            catalog_id: c.id,
            catalog_name: c.name.clone(),
            schema_name: s.name.clone(),
            name: name.to_string(),
            table_type: "MANAGED".into(),
            data_source_format: "ICEBERG".into(),
            storage_location: location.clone(),
            comment: req.properties.get("comment").cloned(),
            properties: req.properties,
            state: if req.stage_create {
                TableState::Staged
            } else {
                TableState::Active
            },
            metadata_location: metadata_location.clone(),
            metadata: Some(serde_json::to_value(&metadata).map_err(anyhow::Error::from)?),
            version: if req.stage_create { 0 } else { 1 },
            audit: Audit::new(&p.name, now),
        };
        uow.tables().insert_table(&table).await?;
        ops.push(TupleOp::Write(RelationTuple::parent(
            AuthzKind::Table,
            id,
            AuthzKind::Schema,
            s.id,
        )));
        ops.push(TupleOp::Write(RelationTuple::owner(
            &p.name,
            AuthzKind::Table,
            id,
        )));
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;

        // The creator owns the table, so it may write it.
        let credential = if vend {
            Some(self.vend(p, &location, Access::ReadWrite).await?)
        } else {
            None
        };
        Ok(LoadedTable {
            metadata_location,
            metadata,
            credential,
            location,
        })
    }

    pub async fn load_table(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
        table: &str,
        vend: bool,
    ) -> AppResult<LoadedTable> {
        let g = self.core.guard("icebergLoadTable", p)?;
        let ns = namespace_name(namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, s, t) = resolve::table(uow.as_mut(), catalog, &ns, table, false).await?;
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
            .filter("filter table MODIFY", AuthzKind::Table, &[t.id])
            .await?
            .first()
            .copied()
            .unwrap_or(false);
        let metadata = parse_metadata(&t)?;
        let credential = if vend {
            let access = if writable {
                Access::ReadWrite
            } else {
                Access::Read
            };
            Some(self.vend(p, &t.storage_location, access).await?)
        } else {
            None
        };
        Ok(LoadedTable {
            metadata_location: t.metadata_location.clone(),
            metadata,
            credential,
            location: t.storage_location,
        })
    }

    pub async fn table_exists(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
        table: &str,
    ) -> AppResult<()> {
        let g = self.core.guard("icebergTableExists", p)?;
        let ns = namespace_name(namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(uow.as_mut(), catalog, &ns, table, false).await?;
        g.check("check table SELECT", AuthzKind::Table, t.id).await
    }

    /// Drops the table's catalog entry, grants and tuples. Data files are not
    /// purged yet (known gap).
    pub async fn drop_table(
        &self,
        p: &Principal,
        catalog: &str,
        namespace: &str,
        table: &str,
    ) -> AppResult<()> {
        let g = self.core.guard("icebergDropTable", p)?;
        let ns = namespace_name(namespace)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table(uow.as_mut(), catalog, &ns, table, true).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let ops = drop_ops(uow.as_mut(), &t).await?;
        uow.tables().delete_table(t.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}

/// Remove a table's grants and list the tuples that must go with it.
async fn drop_ops(uow: &mut dyn crate::ports::UnitOfWork, t: &Table) -> AppResult<Vec<TupleOp>> {
    let grants = uow.grants().remove_all(SecurableKind::Table, t.id).await?;
    let mut ops = vec![
        TupleOp::Delete(RelationTuple::parent(
            AuthzKind::Table,
            t.id,
            AuthzKind::Schema,
            t.schema_id,
        )),
        TupleOp::Delete(RelationTuple::owner(&t.audit.owner, AuthzKind::Table, t.id)),
    ];
    for gr in grants {
        if let Ok(priv_) = crate::domain::Privilege::parse(&gr.privilege) {
            ops.push(TupleOp::Delete(RelationTuple::grant(
                &gr.principal,
                priv_.grant_relation(),
                AuthzKind::Table,
                t.id,
            )));
        }
    }
    Ok(ops)
}
