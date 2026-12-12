//! The gateway channel's foreign catalog calls (ADR-032), next to
//! `control`: `foreign-tables` with the caller's data token, and the
//! listing claim and report with the service token only. Nothing but
//! names, ids, non-secret connection options and column types travel.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::control::{ControlChannel, missing};
use crate::ports::foreign::{
    ForeignConnection, ForeignReads, ForeignTableRef, ListedSchema, ListingChannel, ListingWork,
};
use crate::ports::warehouse::ControlError;

#[derive(Deserialize)]
struct ConnectionDto {
    catalog: String,
    connection_id: Uuid,
    #[serde(default)]
    database_instance_id: Option<Uuid>,
    connection_type: String,
    #[serde(default)]
    options: BTreeMap<String, String>,
    database: String,
}

impl From<ConnectionDto> for ForeignConnection {
    fn from(c: ConnectionDto) -> Self {
        ForeignConnection {
            catalog: c.catalog,
            connection_id: c.connection_id,
            instance_id: c.database_instance_id,
            connection_type: c.connection_type,
            options: c.options,
            database: c.database,
        }
    }
}

#[derive(Deserialize)]
struct TableDto {
    full_name: String,
    catalog: String,
    table_id: Uuid,
    #[serde(default)]
    columns: Vec<String>,
}

#[derive(Deserialize)]
struct TablesDto {
    connections: Vec<ConnectionDto>,
    tables: Vec<TableDto>,
}

#[derive(Deserialize)]
struct ListingDto {
    catalog_id: Uuid,
    account_id: Uuid,
    workspace_id: Uuid,
    connection_id: Uuid,
    #[serde(default)]
    database_instance_id: Option<Uuid>,
    connection_type: String,
    #[serde(default)]
    options: BTreeMap<String, String>,
    database: String,
}

#[derive(Deserialize)]
struct ClaimDto {
    listings: Vec<ListingDto>,
}

#[derive(Serialize)]
struct ReportBody<'a> {
    account_id: Uuid,
    workspace_id: Uuid,
    catalog_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    schemas: Option<&'a [ListedSchema]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a str>,
}

impl ControlChannel {
    /// `POST foreign-tables {tables}` as the caller.
    pub(super) async fn foreign_reads(
        &self,
        data_token: &str,
        tables: &[String],
    ) -> Result<ForeignReads, ControlError> {
        let path = "foreign-tables";
        let body = serde_json::json!({ "tables": tables });
        let dto: TablesDto = self
            .post(path, Some(data_token), &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(ForeignReads {
            connections: dto.connections.into_iter().map(Into::into).collect(),
            tables: dto
                .tables
                .into_iter()
                .map(|t| ForeignTableRef {
                    full_name: t.full_name,
                    catalog: t.catalog,
                    table_id: t.table_id,
                    columns: t.columns,
                })
                .collect(),
        })
    }
}

#[async_trait::async_trait]
impl ListingChannel for ControlChannel {
    async fn claim_listings(
        &self,
        account: Option<Uuid>,
    ) -> Result<Vec<ListingWork>, ControlError> {
        let path = "foreign-listings/claim";
        let body = serde_json::json!({ "account_id": account });
        let dto: ClaimDto = self
            .post(path, None, &body)
            .await?
            .ok_or_else(|| missing(path))?;
        Ok(dto
            .listings
            .into_iter()
            .map(|l| ListingWork {
                catalog_id: l.catalog_id,
                account_id: l.account_id,
                workspace_id: l.workspace_id,
                connection: ForeignConnection {
                    // The listing attaches under its own alias.
                    catalog: String::new(),
                    connection_id: l.connection_id,
                    instance_id: l.database_instance_id,
                    connection_type: l.connection_type,
                    options: l.options,
                    database: l.database,
                },
            })
            .collect())
    }

    async fn report_listing(
        &self,
        work: &ListingWork,
        result: Result<Vec<ListedSchema>, String>,
    ) -> Result<(), ControlError> {
        let body = ReportBody {
            account_id: work.account_id,
            workspace_id: work.workspace_id,
            catalog_id: work.catalog_id,
            schemas: result.as_ref().ok().map(Vec::as_slice),
            error: result.as_ref().err().map(String::as_str),
        };
        let _: Option<serde_json::Value> =
            self.post("foreign-listings/report", None, &body).await?;
        Ok(())
    }
}
