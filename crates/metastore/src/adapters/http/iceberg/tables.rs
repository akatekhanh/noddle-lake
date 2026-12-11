//! Iceberg REST table operations.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};

use super::super::AppState;
use super::super::auth::IcebergCaller;
use super::super::error::IcebergError;
use super::dto::{
    CommitTableRequest, CommitTableResponse, CommitTransactionRequest, CreateTableRequest,
    LoadTableResult,
};
use crate::application::AppError;
use crate::application::iceberg::TableChange;

/// `X-Iceberg-Access-Delegation: vended-credentials` asks for credentials in the response.
fn wants_credentials(h: &HeaderMap) -> bool {
    h.get("x-iceberg-access-delegation")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|m| m.trim() == "vended-credentials"))
}

pub async fn create_table(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    headers: HeaderMap,
    Path((catalog, namespace)): Path<(String, String)>,
    Json(b): Json<CreateTableRequest>,
) -> Result<Json<LoadTableResult>, IcebergError> {
    let t = s
        .services
        .iceberg
        .create_table(
            &p,
            &catalog,
            &namespace,
            b.into(),
            wants_credentials(&headers),
        )
        .await?;
    Ok(Json(t.into()))
}

pub async fn load_table(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    headers: HeaderMap,
    Path((catalog, namespace, table)): Path<(String, String, String)>,
) -> Result<Json<LoadTableResult>, IcebergError> {
    let t = s
        .services
        .iceberg
        .load_table(
            &p,
            &catalog,
            &namespace,
            &table,
            wants_credentials(&headers),
        )
        .await?;
    Ok(Json(t.into()))
}

pub async fn table_exists(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace, table)): Path<(String, String, String)>,
) -> Result<StatusCode, IcebergError> {
    s.services
        .iceberg
        .table_exists(&p, &catalog, &namespace, &table)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn commit_table(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace, table)): Path<(String, String, String)>,
    Json(b): Json<CommitTableRequest>,
) -> Result<Json<CommitTableResponse>, IcebergError> {
    let change = TableChange {
        namespace: namespace.clone(),
        table: table.clone(),
        requirements: b.requirements,
        updates: b.updates,
    };
    let done = s
        .services
        .iceberg
        .commit_table(&p, &catalog, &namespace, &table, change)
        .await?;
    Ok(Json(CommitTableResponse {
        metadata_location: done.metadata_location,
        metadata: done.metadata,
    }))
}

pub async fn drop_table(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path((catalog, namespace, table)): Path<(String, String, String)>,
) -> Result<StatusCode, IcebergError> {
    s.services
        .iceberg
        .drop_table(&p, &catalog, &namespace, &table)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn commit_transaction(
    State(s): State<AppState>,
    IcebergCaller(p): IcebergCaller,
    Path(catalog): Path<String>,
    Json(b): Json<CommitTransactionRequest>,
) -> Result<StatusCode, IcebergError> {
    let mut changes = Vec::with_capacity(b.table_changes.len());
    for c in b.table_changes {
        let id = c
            .identifier
            .ok_or_else(|| AppError::invalid("every table change needs an identifier"))?;
        changes.push(TableChange {
            namespace: id.namespace.join("\u{1f}"),
            table: id.name,
            requirements: c.requirements,
            updates: c.updates,
        });
    }
    s.services
        .iceberg
        .commit_transaction(&p, &catalog, changes)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
