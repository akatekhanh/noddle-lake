//! /api/1.0/lake AI platform (business-spec ai, phase 10): serving
//! endpoints and their usage, vector search endpoints and indexes, feature
//! tables. Calls to models and index queries are served by the AI gateway
//! (x-served-by: ai_gateway), not here.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use crate::application::ai::{CreateFeatureTable, CreateVectorIndex, IndexView};
use crate::domain::ai::index::FeatureColumn;
use crate::domain::ai::{
    EndpointView, FeatureTable, ServingConfig, UsageBucket, VectorEndpointView,
};

#[derive(Deserialize)]
pub struct CreateEndpointRequest {
    pub name: String,
    #[serde(flatten)]
    pub config: ServingConfig,
}

#[derive(Serialize)]
pub struct EndpointDto {
    pub id: String,
    pub name: String,
    pub state: &'static str,
    pub config: ServingConfig,
    pub creator: String,
    pub caller_level: Option<&'static str>,
    pub created_at: i64,
    /// Phase 13: full names of the endpoint's inference tables.
    pub inference_tables: Option<InferenceTablesDto>,
}

#[derive(Serialize)]
pub struct InferenceTablesDto {
    pub payload_table: Option<String>,
    pub traces_table: Option<String>,
}

impl From<EndpointView> for EndpointDto {
    fn from(v: EndpointView) -> Self {
        let e = v.endpoint;
        let t = v.tables;
        let inference_tables =
            (t.payload.is_some() || t.traces.is_some()).then_some(InferenceTablesDto {
                payload_table: t.payload,
                traces_table: t.traces,
            });
        EndpointDto {
            inference_tables,
            id: e.id.to_string(),
            name: e.name,
            state: e.state.as_str(),
            config: e.config,
            creator: e.creator,
            caller_level: v.caller_level.map(|l| l.name()),
            created_at: e.created_at.timestamp_millis(),
        }
    }
}

#[derive(Serialize)]
pub struct EndpointsDto {
    pub endpoints: Vec<EndpointDto>,
}

#[derive(Deserialize)]
pub struct UsageQuery {
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
}

#[derive(Serialize)]
pub struct BucketDto {
    pub start: i64,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub errors: i64,
    pub p50_ms: f64,
    pub p95_ms: f64,
}

impl From<UsageBucket> for BucketDto {
    fn from(b: UsageBucket) -> Self {
        BucketDto {
            start: b.start,
            requests: b.requests,
            input_tokens: b.input_tokens,
            output_tokens: b.output_tokens,
            errors: b.errors,
            p50_ms: b.p50_ms,
            p95_ms: b.p95_ms,
        }
    }
}

#[derive(Serialize)]
pub struct UsageDto {
    pub buckets: Vec<BucketDto>,
}

#[derive(Deserialize)]
pub struct NameRequest {
    pub name: String,
}

#[derive(Serialize)]
pub struct VectorEndpointDto {
    pub id: String,
    pub name: String,
    /// Indexes are served by the AI gateway: nothing to provision.
    pub state: &'static str,
    pub index_count: i64,
    pub creator: String,
    pub caller_level: Option<&'static str>,
}

impl From<VectorEndpointView> for VectorEndpointDto {
    fn from(v: VectorEndpointView) -> Self {
        VectorEndpointDto {
            id: v.endpoint.id.to_string(),
            name: v.endpoint.name,
            state: "ONLINE",
            index_count: v.index_count,
            creator: v.endpoint.creator,
            caller_level: v.caller_level.map(|l| l.name()),
        }
    }
}

#[derive(Serialize)]
pub struct VectorEndpointsDto {
    pub endpoints: Vec<VectorEndpointDto>,
}

#[derive(Deserialize)]
pub struct CreateIndexRequest {
    pub name: String,
    pub endpoint_name: String,
    pub source_table: String,
    pub primary_key: String,
    pub embedding_source_column: String,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<i64>,
    pub sync: Option<String>,
}

#[derive(Serialize)]
pub struct IndexDto {
    pub name: String,
    pub endpoint_name: String,
    pub source_table: String,
    pub primary_key: String,
    pub status: &'static str,
    pub indexed_rows: i64,
    pub last_synced_snapshot: Option<i64>,
}

impl From<IndexView> for IndexDto {
    fn from(v: IndexView) -> Self {
        let i = v.index;
        IndexDto {
            name: i.name,
            endpoint_name: i.endpoint_name,
            source_table: i.source_table,
            primary_key: i.primary_key,
            status: v.status.as_str(),
            indexed_rows: i.indexed_rows,
            last_synced_snapshot: i.last_synced_snapshot,
        }
    }
}

#[derive(Deserialize)]
pub struct ColumnRequest {
    pub name: String,
    #[serde(rename = "type")]
    pub column_type: String,
}

#[derive(Deserialize)]
pub struct CreateFeatureTableRequest {
    pub full_name: String,
    pub primary_keys: Vec<String>,
    pub timestamp_key: Option<String>,
    pub columns: Vec<ColumnRequest>,
    pub comment: Option<String>,
}

#[derive(Serialize)]
pub struct FeatureTableDto {
    pub full_name: String,
    pub primary_keys: Vec<String>,
    pub timestamp_key: Option<String>,
    pub owner: String,
    pub comment: Option<String>,
}

impl From<FeatureTable> for FeatureTableDto {
    fn from(f: FeatureTable) -> Self {
        FeatureTableDto {
            full_name: f.full_name,
            primary_keys: f.primary_keys,
            timestamp_key: f.timestamp_key,
            owner: f.owner,
            comment: f.comment,
        }
    }
}

#[derive(Serialize)]
pub struct FeatureTablesDto {
    pub tables: Vec<FeatureTableDto>,
}

pub async fn list_endpoints(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<EndpointsDto>, UcError> {
    let views = s.services.ai.list_endpoints(&p).await?;
    Ok(Json(EndpointsDto {
        endpoints: views.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateEndpointRequest>,
) -> Result<(StatusCode, Json<EndpointDto>), UcError> {
    let v = s.services.ai.create_endpoint(&p, &b.name, b.config).await?;
    Ok((StatusCode::CREATED, Json(v.into())))
}

pub async fn get_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<EndpointDto>, UcError> {
    Ok(Json(s.services.ai.get_endpoint(&p, &name).await?.into()))
}

pub async fn update_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Json(config): Json<ServingConfig>,
) -> Result<Json<EndpointDto>, UcError> {
    Ok(Json(
        s.services
            .ai
            .update_endpoint(&p, &name, config)
            .await?
            .into(),
    ))
}

pub async fn delete_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.ai.delete_endpoint(&p, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn endpoint_usage(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Query(q): Query<UsageQuery>,
) -> Result<Json<UsageDto>, UcError> {
    let buckets = s
        .services
        .ai
        .endpoint_usage(&p, &name, (q.start_time, q.end_time))
        .await?;
    Ok(Json(UsageDto {
        buckets: buckets.into_iter().map(Into::into).collect(),
    }))
}

pub async fn list_vector_endpoints(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<VectorEndpointsDto>, UcError> {
    let views = s.services.ai.list_vector_endpoints(&p).await?;
    Ok(Json(VectorEndpointsDto {
        endpoints: views.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_vector_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<NameRequest>,
) -> Result<(StatusCode, Json<VectorEndpointDto>), UcError> {
    let v = s.services.ai.create_vector_endpoint(&p, &b.name).await?;
    Ok((StatusCode::CREATED, Json(v.into())))
}

pub async fn delete_vector_endpoint(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.ai.delete_vector_endpoint(&p, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn create_index(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateIndexRequest>,
) -> Result<(StatusCode, Json<IndexDto>), UcError> {
    let req = CreateVectorIndex {
        name: b.name,
        endpoint_name: b.endpoint_name,
        source_table: b.source_table,
        primary_key: b.primary_key,
        embedding_source_column: b.embedding_source_column,
        embedding_endpoint: b.embedding_endpoint,
        embedding_dimension: b.embedding_dimension,
        sync: b.sync,
    };
    let v = s.services.ai.create_index(&p, req).await?;
    Ok((StatusCode::CREATED, Json(v.into())))
}

#[derive(Deserialize)]
pub struct ListIndexesQuery {
    pub endpoint_name: Option<String>,
}

#[derive(Serialize)]
pub struct IndexesDto {
    pub indexes: Vec<IndexDto>,
}

pub async fn list_indexes(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<ListIndexesQuery>,
) -> Result<Json<IndexesDto>, UcError> {
    let views = s
        .services
        .ai
        .list_indexes(&p, q.endpoint_name.as_deref())
        .await?;
    Ok(Json(IndexesDto {
        indexes: views.into_iter().map(Into::into).collect(),
    }))
}

pub async fn get_index(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<IndexDto>, UcError> {
    Ok(Json(s.services.ai.get_index(&p, &name).await?.into()))
}

pub async fn delete_index(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.ai.delete_index(&p, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn sync_index(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<(StatusCode, Json<IndexDto>), UcError> {
    let v = s.services.ai.sync_index(&p, &name).await?;
    Ok((StatusCode::ACCEPTED, Json(v.into())))
}

pub async fn list_feature_tables(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<FeatureTablesDto>, UcError> {
    let tables = s.services.ai.list_feature_tables(&p).await?;
    Ok(Json(FeatureTablesDto {
        tables: tables.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_feature_table(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateFeatureTableRequest>,
) -> Result<(StatusCode, Json<FeatureTableDto>), UcError> {
    let req = CreateFeatureTable {
        full_name: b.full_name,
        primary_keys: b.primary_keys,
        timestamp_key: b.timestamp_key,
        columns: b
            .columns
            .into_iter()
            .map(|c| FeatureColumn {
                name: c.name,
                column_type: c.column_type,
            })
            .collect(),
        comment: b.comment,
    };
    let f = s.services.ai.create_feature_table(&p, req).await?;
    Ok((StatusCode::CREATED, Json(f.into())))
}
