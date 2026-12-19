//! The review app's labels and evaluation dataset appends (phase 17,
//! business-spec ai.review_app and ai.evaluation):
//!
//! - assess: the AI channel's review session (CAN_QUERY; the endpoint's
//!   `<prefix>_assessments` table, created on the first label, and a token
//!   for the endpoint's creator who owns it) - the label is queued for that
//!   table; with a dataset, its dataset session (MODIFY as the caller) comes
//!   first and the example is queued as the caller (AC-AI17-06);
//! - list: the labels table read through the catalog with DuckDB as the
//!   caller (SELECT, checked here with OpenFGA and again by the catalog);
//! - append: examples queued for a dataset's table as the caller.
//!
//! Labels and examples never reach the control plane.

use std::sync::Arc;

use uuid::Uuid;

use super::Clock;
use crate::domain::AiError;
use crate::domain::eval::Example;
use crate::domain::review::{
    Assessment, AssessmentRequest, DEFAULT_ASSESSMENTS, MAX_APPEND, MAX_ASSESSMENTS, assessment,
    example_row, list_sql,
};
use crate::domain::rows::TableKind;
use crate::domain::traces::table_ref;
use crate::ports::agents::ReviewControl;
use crate::ports::{Authorizer, Cancel, EngineRun, LakeRow, LakeRows, WarehouseEngine};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::ports::warehouse::EngineFailure;

/// What the review service is built from.
#[derive(Clone)]
pub struct ReviewDeps {
    pub gate: TokenGate,
    pub authorizer: Arc<dyn Authorizer>,
    pub control: Arc<dyn ReviewControl>,
    pub engine: Arc<dyn WarehouseEngine>,
    pub rows: Arc<dyn LakeRows>,
    pub clock: Clock,
}

/// What a label became.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessed {
    pub assessment_id: String,
    /// The dataset table the example was appended to.
    pub appended_to: Option<String>,
}

pub struct ReviewService {
    deps: ReviewDeps,
}

impl ReviewService {
    pub fn new(deps: ReviewDeps) -> Self {
        Self { deps }
    }

    fn verify(&self, token: &str) -> Result<(), AiError> {
        let claims = self.deps.gate.verify(token, (self.deps.clock)() / 1000)?;
        self.deps.gate.store(&claims)?;
        Ok(())
    }

    /// Label one trace of `endpoint` as the token's caller.
    pub async fn assess(
        &self,
        token: &str,
        endpoint: &str,
        req: AssessmentRequest,
    ) -> Result<Assessed, AiError> {
        self.verify(token)?;
        let req = req.checked()?;
        let dataset = match req
            .dataset
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(table) => {
                let example = req.example().ok_or_else(|| {
                    AiError::Invalid(
                        "INVALID_PARAMETER_VALUE: adding a label to a dataset needs its request"
                            .into(),
                    )
                })?;
                let session = self.deps.control.dataset_session(token, table).await?;
                let cells = example_row(&example, &session.columns)?;
                Some((session, cells))
            }
            None => None,
        };
        let session = self
            .deps
            .control
            .review_session(token, endpoint, true)
            .await?;
        let (Some(table), Some(writer)) = (session.assessments_table, session.writer_token) else {
            return Err(AiError::Unavailable(
                "the review session named no assessments table".into(),
            ));
        };
        let id = Uuid::new_v4().to_string();
        let now = (self.deps.clock)();
        self.deps.rows.push(LakeRow {
            table,
            kind: TableKind::Assessments,
            token: writer,
            cells: req.row(&id, &session.endpoint, &session.principal, now),
        });
        let appended_to = dataset.map(|(d, cells)| {
            self.deps.rows.push(LakeRow {
                table: d.table.clone(),
                kind: TableKind::Dataset,
                token: d.catalog_token,
                cells,
            });
            d.table
        });
        Ok(Assessed {
            assessment_id: id,
            appended_to,
        })
    }

    /// Labels of `endpoint` (of one trace), newest first, as the caller.
    pub async fn list(
        &self,
        token: &str,
        endpoint: &str,
        trace: Option<&str>,
        max_results: Option<u32>,
    ) -> Result<Vec<Assessment>, AiError> {
        let limit = max_results.unwrap_or(DEFAULT_ASSESSMENTS);
        if limit == 0 || limit > MAX_ASSESSMENTS {
            return Err(AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: max_results is 1 to {MAX_ASSESSMENTS}"
            )));
        }
        let d = &self.deps;
        let claims = d.gate.verify(token, (d.clock)() / 1000)?;
        let store = d.gate.store(&claims)?;
        let session = d.control.review_session(token, endpoint, false).await?;
        let (Some(table), Some(table_id)) =
            (session.assessments_table, session.assessments_table_id)
        else {
            return Ok(vec![]);
        };
        let object = format!("table:{table_id}");
        let allowed = d
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_select", &object)
            .await
            .map_err(|e| AiError::Unavailable(e.to_string()))?;
        let denied = || {
            AiError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have SELECT on table {table}."
            ))
        };
        if !allowed {
            return Err(denied());
        }
        let (name, catalog) = table_ref(&table)?;
        let run = EngineRun {
            sql: list_sql(&name, trace, limit)?,
            catalogs: vec![catalog],
            foreign: vec![],
            catalog_token: session.reader_token,
            row_limit: limit,
            threads: None,
            memory_gb: None,
        };
        let out = d
            .engine
            .run(run, Cancel::default())
            .await
            .map_err(|e| match e {
                EngineFailure::PermissionDenied(_) => denied(),
                other => AiError::Unavailable(format!("assessments query failed: {other}")),
            })?;
        Ok(out.rows.rows.iter().filter_map(|r| assessment(r)).collect())
    }

    /// Queue examples for a dataset's table as the caller; how many.
    pub async fn append(
        &self,
        token: &str,
        table: &str,
        rows: Vec<Example>,
    ) -> Result<usize, AiError> {
        self.verify(token)?;
        if rows.is_empty() || rows.len() > MAX_APPEND {
            return Err(AiError::Invalid(format!(
                "INVALID_PARAMETER_VALUE: rows holds 1 to {MAX_APPEND} examples"
            )));
        }
        let session = self.deps.control.dataset_session(token, table).await?;
        let cells = rows
            .iter()
            .map(|e| example_row(e, &session.columns))
            .collect::<Result<Vec<_>, _>>()?;
        let n = cells.len();
        for c in cells {
            self.deps.rows.push(LakeRow {
                table: session.table.clone(),
                kind: TableKind::Dataset,
                token: session.catalog_token.clone(),
                cells: c,
            });
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests;
