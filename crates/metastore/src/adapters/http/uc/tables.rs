//! updateTable (phase 14): the table's comment and its columns' comments,
//! one Iceberg commit (lake_catalog's IcebergService::update_table).

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::TableInfo;
use lake_catalog::application::iceberg::UpdateTable;

#[derive(Deserialize)]
pub struct ColumnComment {
    pub name: String,
    pub comment: String,
}

#[derive(Deserialize)]
pub struct UpdateTableRequest {
    pub comment: Option<String>,
    #[serde(default)]
    pub columns: Vec<ColumnComment>,
}

pub async fn update_table(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
    Json(b): Json<UpdateTableRequest>,
) -> Result<Json<TableInfo>, UcError> {
    let req = UpdateTable {
        comment: b.comment,
        columns: b.columns.into_iter().map(|c| (c.name, c.comment)).collect(),
    };
    let t = s.services.iceberg.update_table(&p, &full_name, req).await?;
    Ok(Json(t.into()))
}
