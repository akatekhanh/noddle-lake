//! The AI gateway's channel into the control plane (phase 10), like the
//! query gateway's (`application::gateway`). The AI gateway calls providers
//! and reads index tables in the data plane; for each request it asks the
//! control plane, with the caller's data token, for what only the control
//! plane knows:
//!
//! - an endpoint session: the endpoint's configuration and, for each served
//!   connection, its id and non-secret base URL (the key stays in the data
//!   plane's secret store), after CAN_QUERY is checked again;
//! - an index session: the index table and its columns, and a short-lived
//!   catalog token for the caller, after SELECT is checked again (loading
//!   the table through the catalog checks it once more);
//! - usage: one M1 event per call (counts and latency, never a payload).
//!
//! None of these carries a prompt, a completion, a row or a secret.

use chrono::Duration;
use uuid::Uuid;

use super::{AiConnection, AiService, ai_connection, load_endpoint, privilege_relation};
use crate::application::gateway::TokenCaller;
use crate::domain::JobTokenClaims;
use crate::domain::ai::{EmbeddingSource, ServingConfig, ServingLevel, UsageEvent};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple, Tenant};
use lake_kernel::ports::Consistency;

/// What the AI gateway needs to serve one call to an endpoint.
#[derive(Clone, Debug, PartialEq)]
pub struct EndpointSession {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub name: String,
    pub config: ServingConfig,
    /// Every connection the configuration serves.
    pub connections: Vec<AiConnection>,
}

/// What the AI gateway needs to query an index. `catalog_token` is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct IndexSession {
    pub principal: String,
    pub index_id: Uuid,
    /// The index table's id (the gateway's SELECT check), full name and catalog.
    pub table_id: Uuid,
    pub table: String,
    pub catalog: String,
    pub primary_key: String,
    pub text_column: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<u32>,
    pub catalog_token: String,
}

impl std::fmt::Debug for IndexSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexSession")
            .field("principal", &self.principal)
            .field("table", &self.table)
            .finish_non_exhaustive()
    }
}

const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";
const NO_SELECT: &str = "PERMISSION_DENIED: you do not have SELECT on this table.";

impl AiService {
    /// The token's principal name: recorded when its data token was minted.
    async fn token_principal(uow: &mut dyn UnitOfWork, caller: &TokenCaller) -> AppResult<String> {
        uow.principals()
            .name_of(caller.principal_id)
            .await?
            .ok_or_else(|| {
                AppError::Unauthenticated("the data token names an unknown principal".into())
            })
    }

    async fn holds(
        &self,
        tenant: Tenant,
        name: &str,
        relation: String,
        on: (AuthzKind, Uuid),
    ) -> AppResult<bool> {
        let tuple = RelationTuple::new(user(name), relation, object(on.0, on.1));
        let context = [RelationTuple::caller(name, tenant.workspace_id)];
        self.core
            .deps
            .authorizer
            .check(
                tenant.account_id,
                &tuple,
                &context,
                Consistency::HigherConsistency,
            )
            .await
    }

    /// The endpoint `name` and its connections, for a caller with CAN_QUERY.
    pub async fn endpoint_session(
        &self,
        caller: TokenCaller,
        name: &str,
    ) -> AppResult<EndpointSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        let relation = ServingLevel::CanQuery.check_relation();
        if !self
            .holds(
                caller.tenant,
                &principal,
                relation,
                (AuthzKind::ServingEndpoint, e.id),
            )
            .await?
        {
            return Err(AppError::PermissionDenied(NO_QUERY.into()));
        }
        let mut connections = Vec::new();
        for c in e.config.connections() {
            connections.push(ai_connection(uow.as_mut(), c).await?);
        }
        Ok(EndpointSession {
            principal,
            endpoint_id: e.id,
            name: e.name,
            config: e.config,
            connections,
        })
    }

    /// Record one call's usage on endpoint `name` of the token's workspace,
    /// as the token's principal (a replayed request id is ignored).
    pub async fn record_usage(
        &self,
        caller: TokenCaller,
        name: &str,
        mut event: UsageEvent,
    ) -> AppResult<()> {
        let mut uow = self.core.begin(caller.tenant).await?;
        event.principal = Self::token_principal(uow.as_mut(), &caller).await?;
        event.endpoint_id = load_endpoint(uow.as_mut(), name).await?.id;
        event.validate()?;
        uow.ai().record_usage(&event).await?;
        uow.commit().await
    }

    /// The index `name` and a catalog token, for a caller with SELECT on it.
    pub async fn index_session(&self, caller: TokenCaller, name: &str) -> AppResult<IndexSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let index = super::vector::load_index(uow.as_mut(), name).await?;
        let relation = privilege_relation(AuthzKind::Table, "SELECT")?;
        if !self
            .holds(
                caller.tenant,
                &principal,
                relation,
                (AuthzKind::Table, index.table_id),
            )
            .await?
        {
            return Err(AppError::PermissionDenied(NO_SELECT.into()));
        }
        let table = uow
            .tables()
            .table_by_id(index.table_id)
            .await?
            .ok_or_else(|| AppError::FailedPrecondition("the index table was dropped".into()))?
            .full_name();
        let ttl = Duration::seconds(self.core.deps.settings.job_token_ttl_secs.max(60));
        let exp = (self.core.now() + ttl).timestamp().min(caller.expires_at);
        let claims = JobTokenClaims::new(&principal, caller.tenant, self.core.new_id(), exp);
        let catalog_token = format!("job:{}", self.core.deps.tokens.sign_job(&claims)?);
        let (embedding_endpoint, embedding_dimension) = match &index.embedding {
            EmbeddingSource::Endpoint(e) => (Some(e.clone()), None),
            EmbeddingSource::Vectors(d) => (None, Some(*d)),
        };
        Ok(IndexSession {
            principal,
            index_id: index.id,
            table_id: index.table_id,
            catalog: table.split('.').next().unwrap_or_default().to_string(),
            table,
            primary_key: index.primary_key.clone(),
            text_column: index.text_column().map(String::from),
            embedding_endpoint,
            embedding_dimension,
            catalog_token,
        })
    }
}
