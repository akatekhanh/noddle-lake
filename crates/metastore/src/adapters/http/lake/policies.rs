//! /api/1.0/lake policies: row filters and column masks as written (MANAGE
//! holders), and resolvePolicies, which the query gateway calls with the
//! caller's data token.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};

use super::super::AppState;
use super::super::auth::{Caller, DataCaller};
use super::super::error::UcError;
use lake_catalog::application::policies::{ResolvedTable, TablePolicyView};
use lake_catalog::domain::{Policy, PolicyExpr};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPolicyRequest {
    pub expression: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveRequest {
    pub table_ids: Vec<String>,
}

#[derive(Serialize)]
pub struct PolicyDto {
    pub expression: String,
    pub updated_by: String,
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct ColumnMaskDto {
    pub column: String,
    pub expression: String,
    pub updated_by: String,
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct TablePoliciesDto {
    pub table_id: String,
    pub full_name: String,
    pub row_filter: Option<PolicyDto>,
    pub column_masks: Vec<ColumnMaskDto>,
}

#[derive(Serialize)]
pub struct ResolvedTableDto {
    pub table_id: String,
    pub select: bool,
    pub row_filter: Option<PolicyExpr>,
    pub column_masks: BTreeMap<String, PolicyExpr>,
}

#[derive(Serialize)]
pub struct ResolveResponse {
    pub tables: Vec<ResolvedTableDto>,
}

fn policy_dto(p: Policy) -> PolicyDto {
    PolicyDto {
        expression: p.sql,
        updated_by: p.updated_by,
        updated_at: p.updated_at.timestamp_millis(),
    }
}

impl From<TablePolicyView> for TablePoliciesDto {
    fn from(v: TablePolicyView) -> Self {
        let mut column_masks = Vec::new();
        for (column, p) in v.policies.column_masks {
            let dto = policy_dto(p);
            column_masks.push(ColumnMaskDto {
                column,
                expression: dto.expression,
                updated_by: dto.updated_by,
                updated_at: dto.updated_at,
            });
        }
        TablePoliciesDto {
            table_id: v.table_id.to_string(),
            full_name: v.full_name,
            row_filter: v.policies.row_filter.map(policy_dto),
            column_masks,
        }
    }
}

impl From<ResolvedTable> for ResolvedTableDto {
    fn from(r: ResolvedTable) -> Self {
        ResolvedTableDto {
            table_id: r.table_id.to_string(),
            select: r.select,
            row_filter: r.policies.row_filter,
            column_masks: r.policies.column_masks,
        }
    }
}

pub async fn get_table_policies(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Result<Json<TablePoliciesDto>, UcError> {
    let v = s.services.policies.get(&p, &full_name).await?;
    Ok(Json(v.into()))
}

pub async fn set_row_filter(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
    Json(b): Json<SetPolicyRequest>,
) -> Result<Json<TablePoliciesDto>, UcError> {
    let v = s
        .services
        .policies
        .set_row_filter(&p, &full_name, &b.expression)
        .await?;
    Ok(Json(v.into()))
}

pub async fn remove_row_filter(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(full_name): Path<String>,
) -> Result<Json<TablePoliciesDto>, UcError> {
    let v = s
        .services
        .policies
        .remove_row_filter(&p, &full_name)
        .await?;
    Ok(Json(v.into()))
}

pub async fn set_column_mask(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((full_name, column)): Path<(String, String)>,
    Json(b): Json<SetPolicyRequest>,
) -> Result<Json<TablePoliciesDto>, UcError> {
    let v = s
        .services
        .policies
        .set_column_mask(&p, &full_name, (&column, &b.expression))
        .await?;
    Ok(Json(v.into()))
}

pub async fn remove_column_mask(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((full_name, column)): Path<(String, String)>,
) -> Result<Json<TablePoliciesDto>, UcError> {
    let v = s
        .services
        .policies
        .remove_column_mask(&p, &full_name, &column)
        .await?;
    Ok(Json(v.into()))
}

/// resolvePolicies: authenticated by the caller's data token (DataCaller).
pub async fn resolve_policies(
    State(s): State<AppState>,
    caller: DataCaller,
    Json(b): Json<ResolveRequest>,
) -> Result<Json<ResolveResponse>, UcError> {
    let tables = s
        .services
        .policies
        .resolve(caller.tenant, caller.principal_id, &b.table_ids)
        .await?;
    Ok(Json(ResolveResponse {
        tables: tables.into_iter().map(Into::into).collect(),
    }))
}
