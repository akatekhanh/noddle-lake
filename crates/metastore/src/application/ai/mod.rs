//! The AI platform (business-spec ai, ADR-026): serving endpoints here;
//! vector search in `vector`, feature tables in `features`, the AI
//! gateway's channel in `channel` and the `vector_sync` job's claim-time
//! spec in `sync`.
//!
//! An endpoint serves external models through OPENAI_COMPATIBLE catalog
//! connections (bring your own key); the AI gateway in the workspace's data
//! plane calls the provider, so prompts and completions never reach this
//! crate. The creator is recorded at creation and never changes: USE
//! CONNECTION on each connection and EXECUTE on each served model are
//! checked as the creator, at create and at every update, so a caller
//! needs only CAN_QUERY. Those checks are explain questions about the
//! creator, not the request's declared checks (openapi x-authz lists only
//! the endpoint's own level).

pub mod agents;
pub mod channel;
mod continuous;
pub mod evaluation;
pub mod feature_session;
pub mod feature_specs;
mod features;
pub mod inference;
pub mod job_access;
pub mod review;
pub mod sync;
mod vector;

use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use crate::domain::ai::config::{EntityTarget, check_name};
use crate::domain::ai::usage::{self, UsageBucket};
use crate::domain::ai::{
    EndpointState, EndpointView, InferenceTableNames, ServingConfig, ServingEndpoint, ServingLevel,
};
use crate::ports::UnitOfWork;
use lake_catalog::application::access;
use lake_catalog::application::iceberg::IcebergService;
use lake_catalog::application::objects::resolve_object;
use lake_catalog::domain::objects::ConnectionType;
use lake_catalog::domain::{ObjectSpec, SecurableKind};
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

pub use feature_specs::{CreateFeatureSpec, FeatureSpecView, FunctionRequest, LookupRequest};
pub use features::CreateFeatureTable;
pub use vector::{CreateVectorIndex, IndexView};

/// The connection type an external model needs (openapi Connection).
pub const AI_CONNECTION_TYPE: &str = "OPENAI_COMPATIBLE";

#[derive(Clone)]
pub struct AiService {
    core: Arc<Core>,
    /// Vector indexes and feature tables are catalog tables.
    iceberg: IcebergService,
}

/// The serving endpoint `name` of the calling workspace, or NOT_FOUND.
pub(super) async fn load_endpoint(
    uow: &mut dyn UnitOfWork,
    name: &str,
) -> AppResult<ServingEndpoint> {
    uow.ai()
        .endpoint_by_name(name)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Object("serving endpoint"), name))
}

/// What `subject` holds, asked as explain questions: one answer per question.
async fn holds(g: &Guard<'_>, subject: &str, questions: &[Question]) -> AppResult<Vec<bool>> {
    let answers = g.explain(subject, questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal("authorizer answered a different count"));
    }
    Ok(answers)
}

/// The catalog relation of a privilege on a securable type (can_*).
fn privilege_relation(kind: AuthzKind, privilege: &str) -> AppResult<String> {
    access::relation_of(Some(kind), privilege)
        .ok_or_else(|| AppError::internal(format!("no relation for {privilege}")))
}

/// Whether `subject` holds `privilege` on `kind:id`.
async fn has_privilege(
    g: &Guard<'_>,
    subject: &str,
    (kind, id): (AuthzKind, Uuid),
    privilege: &str,
) -> AppResult<bool> {
    let question = Question::new(privilege_relation(kind, privilege)?, kind, id);
    Ok(holds(g, subject, &[question]).await?.first() == Some(&true))
}

/// Attach the caller's highest level to each endpoint (group grants count).
async fn endpoint_views(
    g: &Guard<'_>,
    endpoints: Vec<ServingEndpoint>,
) -> AppResult<Vec<EndpointView>> {
    const ASKED: [ServingLevel; 3] = [
        ServingLevel::CanManage,
        ServingLevel::CanQuery,
        ServingLevel::CanView,
    ];
    let mut questions = Vec::with_capacity(endpoints.len() * ASKED.len());
    for e in &endpoints {
        for level in ASKED {
            questions.push(Question::new(
                level.check_relation(),
                AuthzKind::ServingEndpoint,
                e.id,
            ));
        }
    }
    let answers = holds(g, &g.principal().name, &questions).await?;
    let mut out = Vec::with_capacity(endpoints.len());
    for (endpoint, a) in endpoints.into_iter().zip(answers.chunks(ASKED.len())) {
        let at = |i: usize| a.get(i).copied().unwrap_or(false);
        out.push(EndpointView {
            caller_level: ServingLevel::highest(at(0), at(1), at(2)),
            endpoint,
            tables: Default::default(),
        });
    }
    Ok(out)
}

async fn endpoint_view(g: &Guard<'_>, e: ServingEndpoint) -> AppResult<EndpointView> {
    endpoint_views(g, vec![e])
        .await?
        .pop()
        .ok_or_else(|| AppError::internal("endpoint view lost its endpoint"))
}

/// The view with the current names of the endpoint's inference tables.
async fn with_table_names(
    uow: &mut dyn UnitOfWork,
    mut v: EndpointView,
) -> AppResult<EndpointView> {
    let t = v.endpoint.tables;
    v.tables = InferenceTableNames {
        payload: inference::table_name(uow, t.payload).await?,
        traces: inference::table_name(uow, t.traces).await?,
    };
    Ok(v)
}

/// A connection the AI gateway calls: its id and non-secret base URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiConnection {
    pub id: Uuid,
    pub name: String,
    pub base_url: Option<String>,
}

/// The OPENAI_COMPATIBLE connection called `name`, or NOT_FOUND / INVALID.
pub(super) async fn ai_connection(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<AiConnection> {
    let (o, _) = resolve_object(uow, SecurableKind::Connection, name).await?;
    match o.spec {
        ObjectSpec::Connection {
            connection_type: ConnectionType::OpenaiCompatible,
            options,
        } => Ok(AiConnection {
            id: o.id,
            name: o.name,
            base_url: options.get("base_url").cloned(),
        }),
        _ => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: connection {name} is not {AI_CONNECTION_TYPE}"
        ))),
    }
}

/// The creator's right to what the configuration serves: each connection
/// exists, is OPENAI_COMPATIBLE and the creator holds USE CONNECTION; each
/// registered model exists and the creator holds EXECUTE, after which a
/// version that is not an agent is refused, as no model is hosted
/// (ADR-026); an agent version (phase 17) is run by the AI gateway.
async fn check_entities(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    config: &ServingConfig,
    creator: &str,
) -> AppResult<()> {
    for name in config.connections() {
        let c = ai_connection(uow, name).await?;
        if !has_privilege(g, creator, (AuthzKind::Connection, c.id), "USE CONNECTION").await? {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: {creator} does not have USE CONNECTION on connection {name}."
            )));
        }
    }
    let models = config.models();
    for model in &models {
        let (o, _) = resolve_object(uow, SecurableKind::RegisteredModel, model).await?;
        if !has_privilege(g, creator, (AuthzKind::RegisteredModel, o.id), "EXECUTE").await? {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: {creator} does not have EXECUTE on registered model {model}."
            )));
        }
    }
    agents::served_agents(uow, config).await?;
    feature_session::check_served_specs(g, uow, config, creator).await?;
    Ok(())
}

/// The endpoint's ownership and workspace tuples.
fn endpoint_tuples(e: &ServingEndpoint) -> [RelationTuple; 2] {
    [
        RelationTuple::owner(&e.creator, AuthzKind::ServingEndpoint, e.id),
        RelationTuple::workspace(AuthzKind::ServingEndpoint, e.id, e.workspace_id),
    ]
}

/// Whether every served entity is an external model or an agent version
/// (nothing to provision); `check_entities` refuses anything else.
fn all_external(config: &ServingConfig) -> bool {
    config.served_entities.iter().all(|e| {
        matches!(
            e.target(),
            Ok(EntityTarget::External { .. }
                | EntityTarget::ModelVersion { .. }
                | EntityTarget::FeatureSpec { .. })
        )
    })
}

impl AiService {
    pub(super) fn new(core: Arc<Core>, iceberg: IcebergService) -> Self {
        AiService { core, iceberg }
    }

    /// Endpoints of the calling workspace the caller has at least CAN_VIEW on.
    pub async fn list_endpoints(&self, p: &Principal) -> AppResult<Vec<EndpointView>> {
        let g = self.core.guard("listServingEndpoints", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let rows = uow.ai().endpoints().await?;
        let views = endpoint_views(&g, rows).await?;
        let mut out = Vec::new();
        for v in views.into_iter().filter(|v| v.caller_level.is_some()) {
            out.push(with_table_names(uow.as_mut(), v).await?);
        }
        Ok(out)
    }

    /// Record the endpoint with the caller as its creator (CAN_MANAGE).
    pub async fn create_endpoint(
        &self,
        p: &Principal,
        name: &str,
        config: ServingConfig,
    ) -> AppResult<EndpointView> {
        let g = self.core.guard("createServingEndpoint", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        check_name("endpoint", name)?;
        let config = config.validated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        check_entities(&g, uow.as_mut(), &config, &p.name).await?;
        let now = self.core.now();
        let mut endpoint = ServingEndpoint {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            name: name.to_string(),
            state: if all_external(&config) {
                EndpointState::Ready
            } else {
                EndpointState::NotReady
            },
            config,
            creator: p.name.clone(),
            created_at: now,
            updated_at: now,
            tables: Default::default(),
        };
        let mut ops: Vec<TupleOp> = endpoint_tuples(&endpoint)
            .into_iter()
            .map(TupleOp::Write)
            .collect();
        ops.extend(
            self.ensure_inference_tables(&g, uow.as_mut(), &mut endpoint, p.tenant)
                .await?,
        );
        uow.ai().insert_endpoint(&endpoint).await?;
        uow.outbox().enqueue(&ops).await?;
        let view = EndpointView {
            endpoint,
            caller_level: Some(ServingLevel::CanManage),
            tables: Default::default(),
        };
        let view = with_table_names(uow.as_mut(), view).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(view)
    }

    pub async fn get_endpoint(&self, p: &Principal, name: &str) -> AppResult<EndpointView> {
        let g = self.core.guard("getServingEndpoint", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        g.check(
            "check serving_endpoint CAN_VIEW",
            AuthzKind::ServingEndpoint,
            e.id,
        )
        .await?;
        let view = endpoint_view(&g, e).await?;
        with_table_names(uow.as_mut(), view).await
    }

    /// Replace the configuration; the recorded creator's rights are checked again.
    pub async fn update_endpoint(
        &self,
        p: &Principal,
        name: &str,
        config: ServingConfig,
    ) -> AppResult<EndpointView> {
        let g = self.core.guard("updateServingEndpointConfig", p).await?;
        let config = config.validated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut e = load_endpoint(uow.as_mut(), name).await?;
        g.check(
            "check serving_endpoint CAN_MANAGE",
            AuthzKind::ServingEndpoint,
            e.id,
        )
        .await?;
        check_entities(&g, uow.as_mut(), &config, &e.creator).await?;
        e.state = if all_external(&config) {
            EndpointState::Ready
        } else {
            EndpointState::NotReady
        };
        e.config = config;
        e.updated_at = self.core.now();
        let ops = self
            .ensure_inference_tables(&g, uow.as_mut(), &mut e, p.tenant)
            .await?;
        uow.ai().update_endpoint(&e).await?;
        uow.outbox().enqueue(&ops).await?;
        let names = with_table_names(uow.as_mut(), endpoint_view(&g, e).await?).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(names)
    }

    /// Delete the endpoint with its tuples and ACL rows.
    pub async fn delete_endpoint(&self, p: &Principal, name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteServingEndpoint", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        g.check(
            "check serving_endpoint CAN_MANAGE",
            AuthzKind::ServingEndpoint,
            e.id,
        )
        .await?;
        let mut ops: Vec<TupleOp> = endpoint_tuples(&e)
            .into_iter()
            .map(TupleOp::Delete)
            .collect();
        let on = object(AuthzKind::ServingEndpoint, e.id);
        for (_, level, subject) in uow.ai().endpoint_acl(e.id).await? {
            ops.push(TupleOp::Delete(RelationTuple::new(
                subject,
                level.grant_relation(),
                on.clone(),
            )));
        }
        uow.ai().delete_endpoint(e.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// Usage buckets (M1 counts) of the endpoint in [start, end), epoch ms.
    pub async fn endpoint_usage(
        &self,
        p: &Principal,
        name: &str,
        range: (Option<i64>, Option<i64>),
    ) -> AppResult<Vec<UsageBucket>> {
        let g = self.core.guard("getServingEndpointUsage", p).await?;
        let (start, end, width) = usage::window(range.0, range.1, self.core.now())?;
        let mut uow = self.core.begin(p.tenant).await?;
        let e = load_endpoint(uow.as_mut(), name).await?;
        g.check(
            "check serving_endpoint CAN_VIEW",
            AuthzKind::ServingEndpoint,
            e.id,
        )
        .await?;
        let events = uow.ai().usage(e.id, start, end).await?;
        Ok(usage::buckets(&events, start, width))
    }
}
