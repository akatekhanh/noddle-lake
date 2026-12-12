//! A foreign catalog's listing as the data plane reported it (ADR-032),
//! applied to the cached rows: new remote schemas and tables become rows
//! owned by the catalog's owner (with their parent and owner tuples),
//! changed columns replace the cached ones, and what the remote database no
//! longer has is removed with its grants and tuples. No guard and no
//! commit: the caller's unit of work commits the rows with the returned
//! tuple operations.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use lake_kernel::application::{AppResult, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, RelationTuple, TupleOp};
use lake_kernel::ports::IdGenerator;
use uuid::Uuid;

use super::foreign::reach_of;
use super::iceberg::IcebergService;
use crate::domain::foreign::{
    FOREIGN_TABLE_TYPE, RemoteSchema, RemoteTable, bounded, table_metadata,
};
use crate::domain::securable::Audit;
use crate::domain::{Catalog, Privilege, Schema, SecurableKind, Table, TableState};
use crate::ports::CatalogUnitOfWork;

/// Rows read per page while comparing.
const PAGE: usize = 1000;

/// What applying a listing needs besides the rows.
pub struct ListingContext<'a> {
    pub now: DateTime<Utc>,
    pub ids: &'a dyn IdGenerator,
}

/// Every schema of a catalog, by name.
pub(super) async fn all_schemas(
    uow: &mut dyn CatalogUnitOfWork,
    catalog: Uuid,
) -> AppResult<BTreeMap<String, Schema>> {
    let mut out = BTreeMap::new();
    let mut after: Option<String> = None;
    loop {
        let batch = uow
            .catalogs()
            .list_schemas(catalog, after.as_deref(), PAGE)
            .await?;
        let done = batch.len() < PAGE;
        after = batch.last().map(|s| s.name.clone());
        out.extend(batch.into_iter().map(|s| (s.name.clone(), s)));
        if done {
            return Ok(out);
        }
    }
}

/// Every active table of a schema, by name.
async fn all_tables(
    uow: &mut dyn CatalogUnitOfWork,
    schema: Uuid,
) -> AppResult<BTreeMap<String, Table>> {
    let mut out = BTreeMap::new();
    let mut after: Option<String> = None;
    loop {
        let batch = uow
            .tables()
            .list_tables(schema, after.as_deref(), PAGE)
            .await?;
        let done = batch.len() < PAGE;
        after = batch.last().map(|t| t.name.clone());
        out.extend(batch.into_iter().map(|t| (t.name.clone(), t)));
        if done {
            return Ok(out);
        }
    }
}

/// Apply a listing to a foreign catalog; returns the tuples to write and
/// delete. `listing` is bounded first (domain::foreign::bounded).
pub async fn apply_listing(
    uow: &mut dyn CatalogUnitOfWork,
    c: &Catalog,
    listing: Vec<RemoteSchema>,
    ctx: &ListingContext<'_>,
) -> AppResult<Vec<TupleOp>> {
    let format = match reach_of(uow, c).await? {
        Some(reach) => reach.kind(),
        None => return Ok(vec![]),
    };
    let listing = bounded(listing);
    let mut existing = all_schemas(uow, c.id).await?;
    let mut ops = Vec::new();
    let wanted: Vec<&str> = listing.iter().map(|s| s.name.as_str()).collect();
    let gone: Vec<Schema> = existing
        .values()
        .filter(|s| !wanted.contains(&s.name.as_str()))
        .cloned()
        .collect();
    for s in gone {
        existing.remove(&s.name);
        ops.extend(drop_schema(uow, &s).await?);
    }
    for remote in listing {
        let schema = match existing.remove(&remote.name) {
            Some(s) => s,
            None => {
                let (s, tuples) = new_schema(uow, c, &remote.name, ctx).await?;
                ops.extend(tuples);
                s
            }
        };
        let place = Place {
            catalog: c,
            schema: &schema,
            format,
        };
        ops.extend(sync_tables(uow, &place, remote.tables, ctx).await?);
    }
    Ok(ops)
}

/// Where mirrored tables go.
struct Place<'a> {
    catalog: &'a Catalog,
    schema: &'a Schema,
    /// data_source_format of its tables (`POSTGRESQL` or `MYSQL`).
    format: &'static str,
}

async fn new_schema(
    uow: &mut dyn CatalogUnitOfWork,
    c: &Catalog,
    name: &str,
    ctx: &ListingContext<'_>,
) -> AppResult<(Schema, [TupleOp; 2])> {
    let owner = &c.audit.owner;
    let schema = Schema {
        id: ctx.ids.new_id(),
        catalog_id: c.id,
        catalog_name: c.name.clone(),
        name: name.to_string(),
        comment: None,
        properties: BTreeMap::new(),
        audit: Audit::new(owner, ctx.now),
    };
    uow.catalogs().insert_schema(&schema).await?;
    let tuples = [
        TupleOp::Write(RelationTuple::parent(
            AuthzKind::Schema,
            schema.id,
            AuthzKind::Catalog,
            c.id,
        )),
        TupleOp::Write(RelationTuple::owner(owner, AuthzKind::Schema, schema.id)),
    ];
    Ok((schema, tuples))
}

async fn sync_tables(
    uow: &mut dyn CatalogUnitOfWork,
    place: &Place<'_>,
    remote: Vec<RemoteTable>,
    ctx: &ListingContext<'_>,
) -> AppResult<Vec<TupleOp>> {
    let mut existing = all_tables(uow, place.schema.id).await?;
    let mut ops = Vec::new();
    let wanted: Vec<&str> = remote.iter().map(|t| t.name.as_str()).collect();
    let gone: Vec<Table> = existing
        .values()
        .filter(|t| !wanted.contains(&t.name.as_str()))
        .cloned()
        .collect();
    for t in gone {
        existing.remove(&t.name);
        ops.extend(IcebergService::drop_in(uow, &t).await?);
    }
    for rt in remote {
        let metadata = table_metadata(&rt.columns);
        match existing.get(&rt.name) {
            Some(t) if t.metadata.as_ref() == Some(&metadata) => {}
            Some(t) => {
                uow.foreign()
                    .set_table_metadata(t.id, &metadata, ctx.now)
                    .await?;
            }
            None => ops.extend(new_table(uow, place, rt.name, metadata, ctx).await?),
        }
    }
    Ok(ops)
}

async fn new_table(
    uow: &mut dyn CatalogUnitOfWork,
    place: &Place<'_>,
    name: String,
    metadata: serde_json::Value,
    ctx: &ListingContext<'_>,
) -> AppResult<[TupleOp; 2]> {
    let owner = &place.catalog.audit.owner;
    let table = Table {
        id: ctx.ids.new_id(),
        schema_id: place.schema.id,
        catalog_id: place.catalog.id,
        catalog_name: place.catalog.name.clone(),
        schema_name: place.schema.name.clone(),
        name,
        table_type: FOREIGN_TABLE_TYPE.to_string(),
        data_source_format: place.format.to_string(),
        storage_location: String::new(),
        comment: None,
        properties: BTreeMap::new(),
        state: TableState::Active,
        metadata_location: None,
        metadata: Some(metadata),
        version: 0,
        audit: Audit::new(owner, ctx.now),
    };
    uow.tables().insert_table(&table).await?;
    Ok([
        TupleOp::Write(RelationTuple::parent(
            AuthzKind::Table,
            table.id,
            AuthzKind::Schema,
            table.schema_id,
        )),
        TupleOp::Write(RelationTuple::owner(owner, AuthzKind::Table, table.id)),
    ])
}

/// Remove a schema the remote database no longer has (or of a dropped
/// catalog): its tables, its grants and its tuples, then the row.
pub(super) async fn drop_schema(
    uow: &mut dyn CatalogUnitOfWork,
    s: &Schema,
) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    for t in all_tables(uow, s.id).await?.into_values() {
        ops.extend(IcebergService::drop_in(uow, &t).await?);
    }
    let schema_object = object(AuthzKind::Schema, s.id);
    for (gr, stored) in uow.grants().remove_all(SecurableKind::Schema, s.id).await? {
        let Ok(privilege) = Privilege::parse(&gr.privilege) else {
            continue;
        };
        let subject = subjects::of_row(uow, &gr.principal, stored).await?;
        ops.push(TupleOp::Delete(RelationTuple::new(
            subject,
            privilege.grant_relation(),
            schema_object.clone(),
        )));
    }
    ops.push(TupleOp::Delete(RelationTuple::parent(
        AuthzKind::Schema,
        s.id,
        AuthzKind::Catalog,
        s.catalog_id,
    )));
    ops.push(TupleOp::Delete(RelationTuple::owner(
        &s.audit.owner,
        AuthzKind::Schema,
        s.id,
    )));
    uow.foreign().delete_schema(s.id).await?;
    Ok(ops)
}
