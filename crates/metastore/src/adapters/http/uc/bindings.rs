//! UC surface: catalog updates and workspace bindings (Databricks wire shapes).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::CatalogInfo;
use lake_catalog::application::bindings::{UpdateBindings, UpdateCatalog};
use lake_catalog::domain::CatalogBinding;

#[derive(Deserialize)]
pub struct UpdateCatalogRequest {
    pub new_name: Option<String>,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub isolation_mode: Option<String>,
    pub properties: Option<BTreeMap<String, String>>,
}

#[derive(Serialize)]
pub struct BindingDto {
    pub workspace_id: String,
    pub binding_type: &'static str,
}

#[derive(Serialize)]
pub struct BindingsList {
    pub bindings: Vec<BindingDto>,
}

impl From<Vec<CatalogBinding>> for BindingsList {
    fn from(v: Vec<CatalogBinding>) -> Self {
        BindingsList {
            bindings: v
                .into_iter()
                .map(|b| BindingDto {
                    workspace_id: b.workspace_id.to_string(),
                    binding_type: b.binding_type.as_str(),
                })
                .collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct BindingAdd {
    pub workspace_id: String,
    #[serde(default = "read_write")]
    pub binding_type: String,
}

fn read_write() -> String {
    "BINDING_TYPE_READ_WRITE".into()
}

#[derive(Deserialize)]
pub struct BindingRemove {
    pub workspace_id: String,
}

#[derive(Deserialize)]
pub struct UpdateBindingsRequest {
    #[serde(default)]
    pub add: Vec<BindingAdd>,
    #[serde(default)]
    pub remove: Vec<BindingRemove>,
}

pub async fn update_catalog(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(name): Path<String>,
    Json(b): Json<UpdateCatalogRequest>,
) -> Result<Json<CatalogInfo>, UcError> {
    let req = UpdateCatalog {
        new_name: b.new_name,
        comment: b.comment,
        owner: b.owner,
        isolation_mode: b.isolation_mode,
        properties: b.properties,
    };
    let c = s.services.bindings.update_catalog(&p, &name, req).await?;
    Ok(Json(c.into()))
}

pub async fn get_bindings(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((securable_type, name)): Path<(String, String)>,
) -> Result<Json<BindingsList>, UcError> {
    let list = s.services.bindings.get(&p, &securable_type, &name).await?;
    Ok(Json(list.into()))
}

pub async fn update_bindings(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((securable_type, name)): Path<(String, String)>,
    Json(b): Json<UpdateBindingsRequest>,
) -> Result<Json<BindingsList>, UcError> {
    let req = UpdateBindings {
        add: b
            .add
            .into_iter()
            .map(|a| (a.workspace_id, a.binding_type))
            .collect(),
        remove: b.remove.into_iter().map(|r| r.workspace_id).collect(),
    };
    let list = s
        .services
        .bindings
        .update(&p, &securable_type, &name, req)
        .await?;
    Ok(Json(list.into()))
}
