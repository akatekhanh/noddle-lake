//! The account's metastores for the account console (openapi
//! MetastoreInfo): listMetastores, getMetastore, updateMetastore.

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use crate::application::metastores::MetastoreView;
use crate::domain::MetastoreChange;

type Res<T> = Result<Json<T>, UcError>;

#[derive(Serialize)]
pub struct WorkspaceRef {
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct MetastoreInfo {
    pub metastore_id: String,
    pub name: String,
    pub region: Option<String>,
    pub owner: String,
    pub storage_root: String,
    pub external_access_enabled: bool,
    pub catalog_count: i64,
    pub workspaces: Vec<WorkspaceRef>,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    pub updated_at: Option<i64>,
}

impl From<MetastoreView> for MetastoreInfo {
    fn from(v: MetastoreView) -> Self {
        let r = v.record;
        MetastoreInfo {
            metastore_id: r.id.to_string(),
            name: r.name,
            region: r.region,
            owner: r.owner.unwrap_or_default(),
            storage_root: r.storage_root.unwrap_or_default(),
            external_access_enabled: r.external_access_enabled,
            catalog_count: v.catalog_count,
            workspaces: v
                .workspaces
                .into_iter()
                .map(|w| WorkspaceRef {
                    id: w.id.to_string(),
                    name: w.name,
                })
                .collect(),
            created_at: r.created_at.timestamp_millis(),
            created_by: r.created_by,
            updated_at: r.updated_at.map(|t| t.timestamp_millis()),
        }
    }
}

#[derive(Serialize)]
pub struct MetastoresList {
    pub metastores: Vec<MetastoreInfo>,
}

#[derive(Deserialize)]
pub struct UpdateMetastoreDto {
    pub owner: Option<String>,
    pub external_access_enabled: Option<bool>,
}

pub async fn list_metastores(State(s): State<AppState>, Caller(p): Caller) -> Res<MetastoresList> {
    let items = s.services.metastores.list(&p).await?;
    Ok(Json(MetastoresList {
        metastores: items.into_iter().map(Into::into).collect(),
    }))
}

pub async fn get_metastore(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Res<MetastoreInfo> {
    Ok(Json(s.services.metastores.get(&p, &id).await?.into()))
}

pub async fn update_metastore(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdateMetastoreDto>,
) -> Res<MetastoreInfo> {
    let change = MetastoreChange {
        owner: b.owner,
        external_access_enabled: b.external_access_enabled,
    };
    Ok(Json(
        s.services.metastores.update(&p, &id, &change).await?.into(),
    ))
}
