//! UC surface: metastore, catalogs, schemas, tables.

pub mod bindings;
pub mod dto;
pub mod effective;
pub mod foreign;
pub mod grants;
pub mod metastores;
pub mod objects;
pub mod tables;

use axum::Json;
use axum::extract::{Path, Query, State};

use super::AppState;
use super::auth::Caller;
use super::error::UcError;
use dto::*;
use lake_catalog::application::catalogs::{CreateCatalog, CreateSchema};
use lake_kernel::application::AppError;
use lake_kernel::application::PageRequest;

type Res<T> = Result<Json<T>, UcError>;

fn page(q: &PageQuery) -> PageRequest {
    PageRequest {
        max_results: q.max_results,
        page_token: q.page_token.clone(),
    }
}

fn required<'a>(v: &'a Option<String>, name: &str) -> Result<&'a str, UcError> {
    v.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| {
        UcError(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {name} is required"
        )))
    })
}

pub async fn metastore_summary(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Res<MetastoreSummary> {
    let ms = s.services.catalogs.metastore_summary(&p).await?;
    let details = s.services.metastores.details(p.tenant, ms.id).await?;
    let mut out = MetastoreSummary::from(ms);
    out.owner = details.owner;
    out.region = details.region;
    Ok(Json(out))
}

pub async fn list_catalogs(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Res<ListCatalogsResponse> {
    let (items, next) = s
        .services
        .catalogs
        .list_catalogs_browsed(&p, page(&q))
        .await?;
    Ok(Json(ListCatalogsResponse {
        catalogs: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn create_catalog(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateCatalog_>,
) -> Res<CatalogInfo> {
    let req = CreateCatalog {
        name: b.name,
        comment: b.comment,
        properties: b.properties,
        storage_root: b.storage_root,
        connection_name: b.connection_name.filter(|c| !c.is_empty()),
        options: b.options,
    };
    Ok(Json(
        s.services.catalogs.create_catalog(&p, req).await?.into(),
    ))
}

pub async fn get_catalog(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Res<CatalogInfo> {
    Ok(Json(
        s.services
            .catalogs
            .get_catalog_browsed(&p, &name)
            .await?
            .into(),
    ))
}

/// deleteCatalog. Managed storage is not deleted: what the catalog held is
/// recorded as storage orphans (migration 0030) and logged here.
pub async fn delete_catalog(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Query(q): Query<objects::DeleteQuery>,
) -> Res<serde_json::Value> {
    let orphans = s
        .services
        .catalogs
        .delete_catalog(&p, &name, q.force)
        .await?;
    for o in &orphans {
        tracing::info!(
            catalog = %name,
            securable = o.securable.as_str(),
            location = %o.location,
            "catalog dropped; its managed storage is left in place as an orphan"
        );
    }
    Ok(Json(serde_json::json!({})))
}

pub async fn list_schemas(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Res<ListSchemasResponse> {
    let catalog = required(&q.catalog_name, "catalog_name")?;
    foreign::ensure_listed(&s, &p, "listSchemas", catalog).await;
    let (items, next) = s
        .services
        .catalogs
        .list_schemas_browsed(&p, catalog, page(&q))
        .await?;
    Ok(Json(ListSchemasResponse {
        schemas: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn get_schema(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<SchemaInfo> {
    Ok(Json(
        s.services
            .catalogs
            .get_schema_browsed(&p, &full_name)
            .await?
            .into(),
    ))
}

pub async fn create_schema(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateSchema_>,
) -> Res<SchemaInfo> {
    if b.storage_root.is_some() {
        return Err(UcError(AppError::invalid(
            "INVALID_PARAMETER_VALUE: storage_root is not supported (managed storage only)",
        )));
    }
    let req = CreateSchema {
        catalog_name: b.catalog_name,
        name: b.name,
        comment: b.comment,
        properties: b.properties,
    };
    Ok(Json(
        s.services.catalogs.create_schema(&p, req).await?.into(),
    ))
}

pub async fn list_tables(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<PageQuery>,
) -> Res<ListTablesResponse> {
    let catalog = required(&q.catalog_name, "catalog_name")?;
    let schema = required(&q.schema_name, "schema_name")?;
    foreign::ensure_listed(&s, &p, "listTables", catalog).await;
    let (items, next) = s
        .services
        .catalogs
        .list_tables_browsed(&p, catalog, schema, page(&q))
        .await?;
    Ok(Json(ListTablesResponse {
        tables: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn get_table(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Res<TableInfo> {
    Ok(Json(
        s.services
            .catalogs
            .get_table_browsed(&p, &full_name)
            .await?
            .into(),
    ))
}

// DTO names that clash with the application request types.
use dto::CreateCatalog as CreateCatalog_;
use dto::CreateSchema as CreateSchema_;
