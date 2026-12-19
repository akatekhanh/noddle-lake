//! The AI channel's sessions for the review app and evaluation datasets
//! (phase 17, business-spec ai.review_app and ai.evaluation). Like the
//! trace session, they hand the AI gateway table names and catalog tokens -
//! never a row, a label or an example:
//!
//! - review session: an endpoint's `<prefix>_assessments` table next to its
//!   traces table, created on the first label (owned by the endpoint's
//!   creator, like the inference tables), a token for the creator to write
//!   it and one for the caller to read it (SELECT is the catalog's);
//! - dataset session: a registered dataset's table, the evaluation columns
//!   it has and a token for the caller, after MODIFY is checked as the
//!   caller (appending examples).

use std::collections::BTreeMap;

use uuid::Uuid;

use super::{AiService, load_endpoint, privilege_relation};
use crate::application::gateway::TokenCaller;
use crate::domain::ai::ServingEndpoint;
use crate::domain::ai::ServingLevel;
use crate::domain::ai::evaluation::{
    ASSESSMENT_COLUMNS, ASSESSMENTS_OF, dataset_columns, iceberg_schema,
};
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::CreateTable;
use lake_catalog::application::resolve;
use lake_catalog::domain::Table;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";
const NO_VIEW: &str = "PERMISSION_DENIED: you do not have CAN_VIEW on this serving_endpoint.";
const NO_TABLES: &str = "FAILED_PRECONDITION: this serving endpoint has no inference table; enable it to keep labels next to its traces.";

/// Where an endpoint's labels go. Tokens are secret.
#[derive(Clone, PartialEq, Eq)]
pub struct ReviewSession {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub endpoint: String,
    /// None when no label was kept yet (and none is being written).
    pub assessments_table: Option<String>,
    pub assessments_table_id: Option<Uuid>,
    /// Acts for the endpoint's creator (the table's owner); write sessions only.
    pub writer_token: Option<String>,
    /// Acts for the caller.
    pub reader_token: String,
}

impl std::fmt::Debug for ReviewSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewSession")
            .field("principal", &self.principal)
            .field("assessments_table", &self.assessments_table)
            .finish_non_exhaustive()
    }
}

/// A dataset's table as its appender writes it. The token is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct DatasetSession {
    pub principal: String,
    pub table: String,
    pub table_id: Uuid,
    /// The evaluation columns the table has.
    pub columns: Vec<String>,
    pub catalog_token: String,
}

impl std::fmt::Debug for DatasetSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatasetSession")
            .field("principal", &self.principal)
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

impl AiService {
    /// The labels table of endpoint `name`: writing (`create`) needs
    /// CAN_QUERY and creates the table when missing; reading needs CAN_VIEW
    /// and never creates it.
    pub async fn review_session(
        &self,
        caller: TokenCaller,
        name: &str,
        create: bool,
    ) -> AppResult<ReviewSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        let (level, refusal) = if create {
            (ServingLevel::CanQuery, NO_QUERY)
        } else {
            (ServingLevel::CanView, NO_VIEW)
        };
        let on = (AuthzKind::ServingEndpoint, e.id);
        if !self
            .holds(caller.tenant, &principal, level.check_relation(), on)
            .await?
        {
            return Err(AppError::PermissionDenied(refusal.into()));
        }
        let cfg = e
            .config
            .inference_table
            .clone()
            .filter(|t| t.enabled)
            .ok_or_else(|| AppError::FailedPrecondition(NO_TABLES.into()))?;
        let table = self
            .assessments_table(
                uow,
                &e,
                (&cfg.catalog, &cfg.schema, &cfg.table_prefix),
                (caller.tenant, create),
            )
            .await?;
        let writer_token = if create {
            Some(self.catalog_token(&e.creator, caller.tenant, caller.expires_at)?)
        } else {
            None
        };
        Ok(ReviewSession {
            reader_token: self.catalog_token(&principal, caller.tenant, caller.expires_at)?,
            principal,
            endpoint_id: e.id,
            endpoint: e.name,
            assessments_table: table.as_ref().map(|t| t.full_name()),
            assessments_table_id: table.map(|t| t.id),
            writer_token,
        })
    }

    /// The endpoint's assessments table: found by name (and marked as its
    /// own), or created for the endpoint's creator when `create`.
    async fn assessments_table(
        &self,
        mut uow: Box<dyn UnitOfWork>,
        e: &ServingEndpoint,
        (catalog_name, schema_name, prefix): (&str, &str, &str),
        (tenant, create): (Tenant, bool),
    ) -> AppResult<Option<Table>> {
        let (catalog, schema) = resolve::schema(uow.as_mut(), catalog_name, schema_name).await?;
        let table_name = format!("{prefix}_assessments");
        let found = uow
            .tables()
            .table_by_name(schema.id, &table_name, false)
            .await?;
        if let Some(t) = found {
            if t.properties.get(ASSESSMENTS_OF) == Some(&e.id.to_string()) {
                return Ok(Some(t));
            }
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: table {} exists and is not this endpoint's assessments table.",
                t.full_name()
            )));
        }
        if !create {
            return Ok(None);
        }
        let properties = BTreeMap::from([
            (ASSESSMENTS_OF.to_string(), e.id.to_string()),
            (
                "comment".to_string(),
                format!(
                    "Review labels of serving endpoint {}: one row per label, written by the AI gateway.",
                    e.name
                ),
            ),
        ]);
        let req = CreateTable {
            name: table_name,
            location: None,
            schema: serde_json::from_value(iceberg_schema(ASSESSMENT_COLUMNS))
                .map_err(|err| AppError::internal(format!("assessments schema: {err}")))?,
            partition_spec: None,
            write_order: None,
            stage_create: false,
            properties,
        };
        let owner = Principal::new(e.creator.clone(), tenant, false);
        let (t, ops) = self
            .iceberg
            .create_in(uow.as_mut(), &owner, (&catalog, &schema), req)
            .await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, tenant).await?;
        Ok(Some(t))
    }

    /// The registered dataset whose table is `full_name`, for a caller
    /// with MODIFY on it.
    pub async fn dataset_session(
        &self,
        caller: TokenCaller,
        full_name: &str,
    ) -> AppResult<DatasetSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let mut parts = full_name.splitn(3, '.');
        let (Some(c), Some(s), Some(t)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: name the dataset's table as catalog.schema.table",
            ));
        };
        let (_, _, table) = resolve::table(uow.as_mut(), c, s, t, false).await?;
        if uow
            .evaluations()
            .dataset_by_table(table.id)
            .await?
            .is_none()
        {
            return Err(AppError::not_found(
                Missing::Object("evaluation dataset"),
                full_name,
            ));
        }
        let relation = privilege_relation(AuthzKind::Table, "MODIFY")?;
        if !self
            .holds(
                caller.tenant,
                &principal,
                relation,
                (AuthzKind::Table, table.id),
            )
            .await?
        {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have MODIFY on table {}.",
                table.full_name()
            )));
        }
        let columns = dataset_columns(table.metadata.as_ref())?;
        Ok(DatasetSession {
            catalog_token: self.catalog_token(&principal, caller.tenant, caller.expires_at)?,
            principal,
            table: table.full_name(),
            table_id: table.id,
            columns,
        })
    }
}
