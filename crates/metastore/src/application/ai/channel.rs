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
//! - usage: one M1 event per call (counts and latency, never a payload);
//! - a catalog session (phase 16): a short-lived catalog token for the
//!   caller, to read catalog metadata as the caller.
//!
//! None of these carries a prompt, a completion, a row or a secret.

use uuid::Uuid;

use super::inference::InferenceWriter;
use super::{AiConnection, AiService, ai_connection, load_endpoint, privilege_relation};
use crate::application::gateway::TokenCaller;
use crate::domain::ai::config::LimitKey;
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
    /// The groups named by group rate limits the caller belongs to (phase 13).
    pub groups: Vec<String>,
    /// Where the gateway writes inference and trace rows, when enabled.
    pub inference: Option<InferenceWriter>,
    /// Phase 17: the agent versions the endpoint serves, with their
    /// definitions (the gateway runs them).
    pub agents: Vec<super::agents::ServedAgent>,
}

/// What the AI gateway needs to read an endpoint's traces as the caller:
/// the traces table and a catalog token for the caller (secret), so the
/// catalog decides SELECT.
#[derive(Clone, PartialEq, Eq)]
pub struct TraceSession {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub traces_table: String,
    /// Its catalog id (the gateway's own SELECT check).
    pub traces_table_id: Uuid,
    pub catalog_token: String,
}

impl std::fmt::Debug for TraceSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TraceSession")
            .field("principal", &self.principal)
            .field("traces_table", &self.traces_table)
            .finish_non_exhaustive()
    }
}

/// A catalog token for the caller (phase 16). `catalog_token` is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct CatalogSession {
    pub principal: String,
    pub catalog_token: String,
}

impl std::fmt::Debug for CatalogSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogSession")
            .field("principal", &self.principal)
            .finish_non_exhaustive()
    }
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
const NO_VIEW: &str = "PERMISSION_DENIED: you do not have CAN_VIEW on this serving_endpoint.";
const NO_TRACES: &str =
    "FAILED_PRECONDITION: this serving endpoint has no traces table; enable its inference table.";

/// The groups that group rate limits name and `principal` belongs to
/// (directly or nested); nothing else of the directory is read.
async fn limited_groups(
    uow: &mut dyn UnitOfWork,
    config: &ServingConfig,
    principal: &str,
) -> AppResult<Vec<String>> {
    let mut out = Vec::new();
    for limit in &config.rate_limits {
        let Some(group) = limit
            .principal
            .as_deref()
            .filter(|_| limit.key == LimitKey::Group)
        else {
            continue;
        };
        if out.iter().any(|g| g == group) {
            continue;
        }
        if let Some(id) = uow.directory().id_by_name(group).await?
            && uow.directory().is_member(principal, id).await?
        {
            out.push(group.to_string());
        }
    }
    Ok(out)
}

impl AiService {
    /// The token's principal name: recorded when its data token was minted.
    pub(super) async fn token_principal(
        uow: &mut dyn UnitOfWork,
        caller: &TokenCaller,
    ) -> AppResult<String> {
        uow.principals()
            .name_of(caller.principal_id)
            .await?
            .ok_or_else(|| {
                AppError::Unauthenticated("the data token names an unknown principal".into())
            })
    }

    pub(super) async fn holds(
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
        let groups = limited_groups(uow.as_mut(), &e.config, &principal).await?;
        let inference = self
            .inference_writer(uow.as_mut(), caller.tenant, &e, caller.expires_at)
            .await?;
        let agents = super::agents::served_agents(uow.as_mut(), &e.config).await?;
        Ok(EndpointSession {
            principal,
            endpoint_id: e.id,
            name: e.name,
            config: e.config,
            connections,
            groups,
            inference,
            agents,
        })
    }

    /// The traces table of endpoint `name` and a catalog token for the
    /// caller, who needs CAN_VIEW on the endpoint (SELECT is the catalog's).
    pub async fn trace_session(&self, caller: TokenCaller, name: &str) -> AppResult<TraceSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        let relation = ServingLevel::CanView.check_relation();
        if !self
            .holds(
                caller.tenant,
                &principal,
                relation,
                (AuthzKind::ServingEndpoint, e.id),
            )
            .await?
        {
            return Err(AppError::PermissionDenied(NO_VIEW.into()));
        }
        let no_traces = || AppError::FailedPrecondition(NO_TRACES.into());
        let traces_table_id = e.tables.traces.ok_or_else(no_traces)?;
        let traces_table = super::inference::table_name(uow.as_mut(), Some(traces_table_id))
            .await?
            .ok_or_else(no_traces)?;
        let catalog_token = self.catalog_token(&principal, caller.tenant, caller.expires_at)?;
        Ok(TraceSession {
            principal,
            endpoint_id: e.id,
            traces_table,
            traces_table_id,
            catalog_token,
        })
    }

    /// A catalog token for the data token's principal and workspace, expiring
    /// no later than the data token (phase 16, AC-AI16-05): the AI gateway
    /// reads catalog metadata with it as the caller (the SQL assistant's and
    /// Q&A spaces' grounding), so the catalog's browse rule decides.
    pub async fn catalog_session(&self, caller: TokenCaller) -> AppResult<CatalogSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let catalog_token = self.catalog_token(&principal, caller.tenant, caller.expires_at)?;
        Ok(CatalogSession {
            principal,
            catalog_token,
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
        let catalog_token = self.catalog_token(&principal, caller.tenant, caller.expires_at)?;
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
