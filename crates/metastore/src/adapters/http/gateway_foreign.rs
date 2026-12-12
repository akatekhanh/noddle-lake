//! The query gateway's channel for foreign catalogs (ADR-032), next to
//! `gateway`: not openapi operations, every call carries the gateway's
//! service token.
//!
//! - `POST foreign-tables {tables}` (and the caller's data token): which of
//!   a statement's tables are in foreign catalogs, with their ids, cached
//!   columns and each catalog's connection (never a secret), or the
//!   database instance whose database it mirrors (`database_instance_id`).
//! - `POST foreign-listings/claim {account_id}`: pending listings of
//!   remote databases for this data plane to run.
//! - `POST foreign-listings/report {account_id, workspace_id, catalog_id,
//!   schemas | error}`: one listing's schemas, tables and column types (M1).

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AppState;
use super::error::UcError;
use super::gateway::{caller, gateway};
use crate::application::gateway_foreign::ForeignReport;
use lake_catalog::domain::foreign::{RemoteColumn, RemoteSchema, RemoteTable};

const BASE: &str = "/internal/gateway/v1";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/foreign-tables"), post(foreign_tables))
        .route(&format!("{BASE}/foreign-listings/claim"), post(claim))
        .route(&format!("{BASE}/foreign-listings/report"), post(report))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TablesRequest {
    pub tables: Vec<String>,
}

/// `connection_id` is the nil UUID for a database instance's catalog, so a
/// gateway that predates `database_instance_id` still parses the reply.
#[derive(Serialize)]
pub struct ConnectionDto {
    pub catalog: String,
    pub connection_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database_instance_id: Option<Uuid>,
    pub connection_type: String,
    pub options: BTreeMap<String, String>,
    pub database: String,
}

#[derive(Serialize)]
pub struct TableDto {
    pub full_name: String,
    pub catalog: String,
    pub table_id: Uuid,
    pub columns: Vec<String>,
}

#[derive(Serialize)]
pub struct TablesDto {
    pub connections: Vec<ConnectionDto>,
    pub tables: Vec<TableDto>,
}

async fn foreign_tables(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<TablesRequest>,
) -> Result<Json<TablesDto>, UcError> {
    let c = caller(&s, &headers).await?;
    let reads = s.services.gateway.foreign_tables(c, &b.tables).await?;
    Ok(Json(TablesDto {
        connections: reads
            .connections
            .into_iter()
            .map(|c| ConnectionDto {
                catalog: c.catalog,
                connection_id: c.connection_id.unwrap_or_default(),
                database_instance_id: c.instance_id,
                connection_type: c.connection_type,
                options: c.options,
                database: c.database,
            })
            .collect(),
        tables: reads
            .tables
            .into_iter()
            .map(|t| TableDto {
                full_name: t.full_name,
                catalog: t.catalog,
                table_id: t.table_id,
                columns: t.columns,
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimRequest {
    #[serde(default)]
    pub account_id: Option<Uuid>,
}

/// `connection_id` as in ConnectionDto.
#[derive(Serialize)]
pub struct ListingDto {
    pub catalog_id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub connection_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database_instance_id: Option<Uuid>,
    pub connection_type: String,
    pub options: BTreeMap<String, String>,
    pub database: String,
}

#[derive(Serialize)]
pub struct ClaimDto {
    pub listings: Vec<ListingDto>,
}

async fn claim(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<ClaimRequest>,
) -> Result<Json<ClaimDto>, UcError> {
    gateway(&s, &headers)?;
    if let Some(account) = b.account_id {
        s.services.tenancy.served(account).await?;
    }
    let work = s.services.gateway.claim_foreign(b.account_id).await?;
    let mut listings = Vec::with_capacity(work.len());
    for w in work {
        // A process serves only its own accounts (byoc, hybrid).
        if s.services.tenancy.served(w.account_id).await.is_err() {
            continue;
        }
        listings.push(ListingDto {
            catalog_id: w.catalog_id,
            account_id: w.account_id,
            workspace_id: w.workspace_id,
            connection_id: w.connection_id.unwrap_or_default(),
            database_instance_id: w.instance_id,
            connection_type: w.connection_type,
            options: w.options,
            database: w.database,
        });
    }
    Ok(Json(ClaimDto { listings }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnBody {
    pub name: String,
    pub data_type: String,
    #[serde(default = "yes")]
    pub nullable: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableBody {
    pub name: String,
    #[serde(default)]
    pub columns: Vec<ColumnBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaBody {
    pub name: String,
    #[serde(default)]
    pub tables: Vec<TableBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportRequest {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub catalog_id: Uuid,
    #[serde(default)]
    pub schemas: Option<Vec<SchemaBody>>,
    #[serde(default)]
    pub error: Option<String>,
}

fn remote(schemas: Vec<SchemaBody>) -> Vec<RemoteSchema> {
    schemas
        .into_iter()
        .map(|s| RemoteSchema {
            name: s.name,
            tables: s
                .tables
                .into_iter()
                .map(|t| RemoteTable {
                    name: t.name,
                    columns: t
                        .columns
                        .into_iter()
                        .map(|c| RemoteColumn {
                            name: c.name,
                            data_type: c.data_type,
                            nullable: c.nullable,
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

async fn report(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<ReportRequest>,
) -> Result<StatusCode, UcError> {
    gateway(&s, &headers)?;
    s.services.tenancy.served(b.account_id).await?;
    let result = match (b.schemas, b.error) {
        (_, Some(error)) => Err(error),
        (Some(schemas), None) => Ok(remote(schemas)),
        (None, None) => Ok(vec![]),
    };
    let report = ForeignReport {
        account_id: b.account_id,
        workspace_id: b.workspace_id,
        catalog_id: b.catalog_id,
        result,
    };
    s.services.gateway.apply_foreign(report).await?;
    Ok(StatusCode::NO_CONTENT)
}
