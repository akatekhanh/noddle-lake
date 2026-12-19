//! Batch inference in jobs (phase 14, P14c; business-spec ai.ai_functions,
//! AC-AI14-05): what a claimed sql job's worker needs to call its data
//! plane's AI gateway - a data token of the job's run-as principal for the
//! job's workspace (createDataToken's claims) and the workspace's AI
//! function defaults (getAiFunctionSettings' fields). Sent on the agent
//! stream (agent.proto JobSpec.ai) only when the statement mentions an
//! ai_ function or vector_search and the account has the ai product.
//!
//! The token names a principal and grants nothing: the AI gateway checks
//! CAN_QUERY (SELECT on an index) as run_as on every call. It lives as long
//! as the job token, capped at `AI_JOB_TOKEN_MAX_SECS`. Prompts and answers
//! never come here (M2); only the job's counts do (`domain::job_ai`).

use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

use crate::application::Core;
use crate::domain::job_ai::mentions_ai;
use crate::domain::token::DataTokenClaims;
use crate::domain::{Job, JobKind, Product};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;
use lake_kernel::domain::principal::principal_id;

/// Longest life of a job's AI data token, whatever the job token's.
pub const AI_JOB_TOKEN_MAX_SECS: i64 = 6 * 60 * 60;

/// agent.proto AiAccess. `data_token` is secret: Debug never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct JobAiAccess {
    pub data_token: String,
    /// AiFunctionSettings' chat_endpoint, embedding_endpoint and
    /// task_endpoints as JSON (endpoint names, M1).
    pub defaults_json: String,
}

impl std::fmt::Debug for JobAiAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JobAiAccess")
            .field("defaults_json", &self.defaults_json)
            .finish_non_exhaustive()
    }
}

/// The token's lifetime: the job token's, at most `AI_JOB_TOKEN_MAX_SECS`.
pub fn token_ttl(job_token_ttl_secs: i64) -> Duration {
    Duration::seconds(job_token_ttl_secs.clamp(60, AI_JOB_TOKEN_MAX_SECS))
}

/// Whether a job gets AI access at claim: a sql job whose statement may
/// call an AI function, or an evaluation job (phase 17), which calls the
/// AI gateway for every row.
pub fn wants_ai(job: &Job, sql: &str) -> bool {
    (job.kind == JobKind::Sql && mentions_ai(sql)) || job.kind == JobKind::Evaluation
}

/// The AI access of a claimed sql job, or None when the account has no ai
/// product (its functions then fail with FAILED_PRECONDITION in the worker).
pub async fn for_job(core: &Core, job: &Job, account: Uuid) -> AppResult<Option<JobAiAccess>> {
    let acct = super::super::tenancy::load(core, account).await?;
    if !acct.has_product(Product::Ai) {
        return Ok(None);
    }
    let store = acct
        .fga_store
        .ok_or_else(|| AppError::internal("the account has no authorization store"))?;
    let tenant = Tenant {
        account_id: account,
        workspace_id: job.workspace_id,
    };
    let mut uow = core.begin(tenant).await?;
    // The gateway's channel reads the name behind the token's id from here.
    let id = principal_id(&job.run_as);
    uow.principals().record(id, &job.run_as).await?;
    let settings = uow.ai_functions().ai_function_settings().await?;
    uow.commit().await?;
    let d = settings.unwrap_or_default().defaults;
    let defaults_json = json!({
        "chat_endpoint": d.chat_endpoint,
        "embedding_endpoint": d.embedding_endpoint,
        "task_endpoints": d.task_endpoints,
    })
    .to_string();
    let exp = (core.now() + token_ttl(core.deps.settings.job_token_ttl_secs)).timestamp();
    let claims = DataTokenClaims::new(id, job.workspace_id, exp).in_account(account, &store);
    Ok(Some(JobAiAccess {
        data_token: core.deps.tokens.sign_data(&claims)?,
        defaults_json,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_lives_as_the_job_token_within_the_cap() {
        assert_eq!(token_ttl(3600), Duration::seconds(3600));
        assert_eq!(token_ttl(10), Duration::seconds(60));
        assert_eq!(
            token_ttl(48 * 3600),
            Duration::seconds(AI_JOB_TOKEN_MAX_SECS)
        );
    }

    #[test]
    fn debug_never_prints_the_token() {
        let a = JobAiAccess {
            data_token: "tok-secret".into(),
            defaults_json: "{}".into(),
        };
        assert!(!format!("{a:?}").contains("secret"));
    }
}
