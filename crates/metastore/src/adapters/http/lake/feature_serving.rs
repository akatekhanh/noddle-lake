//! /api/1.0/lake online feature serving (business-spec ai.feature_serving,
//! phase 17 P17c): online tables and feature specs. Feature calls are
//! served by the AI gateway (queryServingEndpoint), not here.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::oltp::SyncedTableDto;
use crate::application::ai::{CreateFeatureSpec, FeatureSpecView, FunctionRequest, LookupRequest};
use crate::application::oltp::{CreateOnlineTable, OnlineTableView};

#[derive(Deserialize)]
pub struct CreateOnlineTableRequest {
    pub feature_table: String,
    pub database_instance: String,
    pub target_table: Option<String>,
    pub mode: Option<String>,
}

#[derive(Serialize)]
pub struct OnlineTableDto {
    pub feature_table: String,
    pub feature_table_id: String,
    pub primary_keys: Vec<String>,
    pub database_instance: String,
    pub synced_table: SyncedTableDto,
    pub state: &'static str,
    pub source_snapshot_id: Option<i64>,
    pub behind_source: bool,
}

impl From<OnlineTableView> for OnlineTableDto {
    fn from(v: OnlineTableView) -> Self {
        OnlineTableDto {
            feature_table: v.feature_table,
            feature_table_id: v.synced.source_table_id.to_string(),
            primary_keys: v.primary_keys,
            database_instance: v.instance,
            state: v.state.as_str(),
            source_snapshot_id: v.source_snapshot,
            behind_source: v.behind,
            synced_table: v.synced.into(),
        }
    }
}

#[derive(Serialize)]
pub struct OnlineTablesDto {
    pub online_tables: Vec<OnlineTableDto>,
}

pub async fn list_online_tables(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<OnlineTablesDto>, UcError> {
    let tables = s.services.oltp.list_online_tables(&p).await?;
    Ok(Json(OnlineTablesDto {
        online_tables: tables.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_online_table(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateOnlineTableRequest>,
) -> Result<(StatusCode, Json<OnlineTableDto>), UcError> {
    let req = CreateOnlineTable {
        feature_table: b.feature_table,
        instance: b.database_instance,
        target_table: b.target_table,
        mode: b.mode,
    };
    let t = s.services.oltp.create_online_table(&p, req).await?;
    Ok((StatusCode::CREATED, Json(t.into())))
}

#[derive(Deserialize)]
pub struct LookupBody {
    pub table: String,
    #[serde(default)]
    pub lookup_key: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
}

#[derive(Deserialize)]
pub struct FunctionBody {
    pub function: String,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
    pub output_name: String,
}

#[derive(Deserialize)]
pub struct CreateFeatureSpecRequest {
    pub full_name: String,
    #[serde(default)]
    pub lookups: Vec<LookupBody>,
    #[serde(default)]
    pub functions: Vec<FunctionBody>,
    pub comment: Option<String>,
}

#[derive(Serialize)]
pub struct FeatureSpecDto {
    pub full_name: String,
    pub lookups: Value,
    pub functions: Value,
    pub outputs: Vec<String>,
    pub owner: String,
    pub comment: Option<String>,
    pub created_at: i64,
    pub browse_only: bool,
}

impl From<FeatureSpecView> for FeatureSpecDto {
    fn from(v: FeatureSpecView) -> Self {
        // The API names tables and functions; their ids stay internal.
        let lookups = v
            .lookups
            .iter()
            .map(|l| {
                serde_json::json!({
                    "table": l.table, "lookup_key": l.lookup_key,
                    "features": l.features, "rename": l.rename,
                })
            })
            .collect();
        let functions = v
            .functions
            .iter()
            .map(|f| {
                serde_json::json!({
                    "function": f.function, "bindings": f.bindings, "output_name": f.output_name,
                })
            })
            .collect();
        FeatureSpecDto {
            outputs: v.outputs(),
            full_name: v.object.full_name(),
            lookups: Value::Array(lookups),
            functions: Value::Array(functions),
            owner: v.object.audit.owner,
            comment: v.object.comment,
            created_at: v.object.audit.created_at.timestamp_millis(),
            browse_only: v.browse_only,
        }
    }
}

#[derive(Serialize)]
pub struct FeatureSpecsDto {
    pub feature_specs: Vec<FeatureSpecDto>,
}

pub async fn list_feature_specs(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Result<Json<FeatureSpecsDto>, UcError> {
    let specs = s.services.ai.list_feature_specs(&p).await?;
    Ok(Json(FeatureSpecsDto {
        feature_specs: specs.into_iter().map(Into::into).collect(),
    }))
}

pub async fn create_feature_spec(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<CreateFeatureSpecRequest>,
) -> Result<(StatusCode, Json<FeatureSpecDto>), UcError> {
    let req = CreateFeatureSpec {
        full_name: b.full_name,
        lookups: b
            .lookups
            .into_iter()
            .map(|l| LookupRequest {
                table: l.table,
                lookup_key: l.lookup_key,
                features: l.features,
                rename: l.rename,
            })
            .collect(),
        functions: b
            .functions
            .into_iter()
            .map(|f| FunctionRequest {
                function: f.function,
                bindings: f.bindings,
                output_name: f.output_name,
            })
            .collect(),
        comment: b.comment,
    };
    let spec = s.services.ai.create_feature_spec(&p, req).await?;
    Ok((StatusCode::CREATED, Json(spec.into())))
}

pub async fn get_feature_spec(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
) -> Result<Json<FeatureSpecDto>, UcError> {
    Ok(Json(
        s.services.ai.get_feature_spec(&p, &name).await?.into(),
    ))
}
