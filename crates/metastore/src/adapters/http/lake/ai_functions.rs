//! /api/1.0/lake/workspaces/{id}/ai-functions: the workspace's AI function
//! defaults (openapi AiFunctionSettings, phase 14).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use crate::domain::ai_functions::{AiFunctionDefaults, AiFunctionSettings};

/// updateAiFunctionSettings' body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateAiFunctionSettings {
    #[serde(default)]
    pub chat_endpoint: Option<String>,
    #[serde(default)]
    pub embedding_endpoint: Option<String>,
    #[serde(default)]
    pub task_endpoints: BTreeMap<String, String>,
}

impl From<UpdateAiFunctionSettings> for AiFunctionDefaults {
    fn from(b: UpdateAiFunctionSettings) -> Self {
        AiFunctionDefaults {
            chat_endpoint: b.chat_endpoint,
            embedding_endpoint: b.embedding_endpoint,
            task_endpoints: b.task_endpoints,
        }
    }
}

/// openapi AiFunctionSettings.
#[derive(Serialize)]
pub struct AiFunctionSettingsDto {
    pub chat_endpoint: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub task_endpoints: BTreeMap<String, String>,
    pub updated_by: Option<String>,
    /// Epoch milliseconds.
    pub updated_at: Option<i64>,
}

impl From<AiFunctionSettings> for AiFunctionSettingsDto {
    fn from(s: AiFunctionSettings) -> Self {
        AiFunctionSettingsDto {
            chat_endpoint: s.defaults.chat_endpoint,
            embedding_endpoint: s.defaults.embedding_endpoint,
            task_endpoints: s.defaults.task_endpoints,
            updated_by: s.updated_by,
            updated_at: s.updated_at.map(|t| t.timestamp_millis()),
        }
    }
}

pub async fn get_ai_function_settings(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<Json<AiFunctionSettingsDto>, UcError> {
    Ok(Json(s.services.ai_functions.get(&p, &id).await?.into()))
}

pub async fn update_ai_function_settings(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdateAiFunctionSettings>,
) -> Result<Json<AiFunctionSettingsDto>, UcError> {
    let settings = s.services.ai_functions.update(&p, &id, b.into()).await?;
    Ok(Json(settings.into()))
}
