//! Iceberg REST surface under /api/2.1/unity-catalog/iceberg (Iceberg error model).

pub(super) mod dto;
pub mod tables;

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;

use super::AppState;
use super::auth::IcebergCaller;
use super::error::IcebergError;
use dto::*;
use lake_catalog::domain::Schema;
use lake_kernel::application::PageRequest;

type Res<T> = Result<Json<T>, IcebergError>;

fn page(q: &IcebergQuery) -> PageRequest {
    PageRequest {
        max_results: q.page_size,
        page_token: q.page_token.clone(),
    }
}

fn namespace_of(s: Schema) -> NamespaceResponse {
    let mut properties = s.properties;
    if let Some(c) = s.comment {
        properties.insert("comment".into(), c);
    }
    properties.insert("owner".into(), s.audit.owner);
    NamespaceResponse {
        namespace: vec![s.name],
        properties,
    }
}

pub async fn config(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Query(q): Query<IcebergQuery>,
) -> Res<ConfigResponse> {
    let cfg = s
        .services
        .iceberg
        .config(&p, q.warehouse.as_deref())
        .await?;
    Ok(Json(ConfigResponse {
        defaults: BTreeMap::new(),
        overrides: BTreeMap::from([("prefix".to_string(), cfg.prefix)]),
        endpoints: ENDPOINTS.to_vec(),
    }))
}

pub async fn list_namespaces(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path(catalog): Path<String>,
    Query(q): Query<IcebergQuery>,
) -> Res<ListNamespacesResponse> {
    let (items, next) = s
        .services
        .iceberg
        .list_namespaces(&p, &catalog, q.parent.as_deref(), page(&q))
        .await?;
    Ok(Json(ListNamespacesResponse {
        namespaces: items.into_iter().map(|s| vec![s.name]).collect(),
        next_page_token: next,
    }))
}

pub async fn create_namespace(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path(catalog): Path<String>,
    Json(b): Json<CreateNamespaceRequest>,
) -> Res<NamespaceResponse> {
    let schema = s
        .services
        .iceberg
        .create_namespace(&p, &catalog, &b.namespace, b.properties)
        .await?;
    Ok(Json(namespace_of(schema)))
}

pub async fn load_namespace(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace)): Path<(String, String)>,
) -> Res<NamespaceResponse> {
    Ok(Json(namespace_of(
        s.services
            .iceberg
            .load_namespace(&p, &catalog, &namespace)
            .await?,
    )))
}

pub async fn namespace_exists(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace)): Path<(String, String)>,
) -> Result<StatusCode, IcebergError> {
    s.services
        .iceberg
        .namespace_exists(&p, &catalog, &namespace)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_tables(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace)): Path<(String, String)>,
    Query(q): Query<IcebergQuery>,
) -> Res<ListTablesResponse> {
    let (items, next) = s
        .services
        .iceberg
        .list_tables(&p, &catalog, &namespace, page(&q))
        .await?;
    let identifiers = items
        .into_iter()
        .map(|t| TableIdentifier {
            namespace: vec![t.schema_name],
            name: t.name,
        })
        .collect();
    Ok(Json(ListTablesResponse {
        identifiers,
        next_page_token: next,
    }))
}
