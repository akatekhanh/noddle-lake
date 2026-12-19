//! Feature serving endpoints (business-spec ai.feature_serving, phase 17
//! P17c). A served entity of entity_type feature_spec names a feature spec;
//! its creator needs EXECUTE on it when the configuration is saved. The AI
//! gateway asks the AI channel's feature-session per call: after CAN_QUERY
//! for the caller, the endpoint creator's EXECUTE on the spec and each
//! on-demand function and SELECT on each lookup table are checked again
//! (the endpoint's identity, like a served model's), and the answer holds
//! only names: each lookup's database, Postgres table and keys, and each
//! function's parameters and SQL body (M1). No key or value comes here.

use std::collections::BTreeMap;

use serde::Serialize;
use uuid::Uuid;

use super::{AiService, has_privilege, load_endpoint, privilege_relation};
use crate::application::gateway::TokenCaller;
use crate::application::oltp::online::primary_keys;
use crate::domain::ai::ServingLevel;
use crate::domain::ai::config::EntityTarget;
use crate::domain::ai::feature_serving::feature_specs;
use crate::domain::ai::{ServingConfig, ServingEndpoint};
use crate::ports::UnitOfWork;
use lake_catalog::application::objects::resolve_object;
use lake_catalog::domain::feature_spec::{FeatureLookup, OnDemandFeature};
use lake_catalog::domain::objects::FunctionParam;
use lake_catalog::domain::{ObjectSpec, SecurableKind};
use lake_kernel::application::{AppError, AppResult, Guard};
use lake_kernel::domain::AuthzKind;

const NO_QUERY: &str = "PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint.";

/// One lookup as the gateway runs it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LookupSession {
    pub table: String,
    /// The instance's Postgres database and the online table in it.
    pub database: String,
    pub pg_table: String,
    pub primary_keys: Vec<String>,
    pub lookup_key: Vec<String>,
    pub features: Vec<String>,
    pub rename: BTreeMap<String, String>,
    pub synced_snapshot_id: Option<i64>,
    /// Epoch milliseconds of the copy served.
    pub synced_at: Option<i64>,
}

/// One on-demand function as the gateway evaluates it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FunctionSession {
    pub function: String,
    pub params: Vec<FunctionParam>,
    pub data_type: String,
    pub definition: String,
    pub bindings: BTreeMap<String, String>,
    pub output_name: String,
}

/// What the AI gateway needs to answer one feature call.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeatureSession {
    pub principal: String,
    pub endpoint_id: Uuid,
    pub served_entity: String,
    pub spec: String,
    pub lookups: Vec<LookupSession>,
    pub functions: Vec<FunctionSession>,
}

fn precondition(msg: String) -> AppError {
    AppError::FailedPrecondition(format!("FAILED_PRECONDITION: {msg}"))
}

/// The feature spec called `name` and its definition.
async fn load_spec(
    uow: &mut dyn UnitOfWork,
    name: &str,
) -> AppResult<(Uuid, Vec<FeatureLookup>, Vec<OnDemandFeature>)> {
    let (o, _) = resolve_object(uow, SecurableKind::Function, name).await?;
    match o.spec {
        ObjectSpec::FeatureSpec { lookups, functions } => Ok((o.id, lookups, functions)),
        _ => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: function {name} is not a feature spec"
        ))),
    }
}

/// The creator's EXECUTE on each feature spec `config` serves (endpoint
/// create and update; explain questions about the creator, like a model's).
pub(super) async fn check_served_specs(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    config: &ServingConfig,
    creator: &str,
) -> AppResult<()> {
    for spec in feature_specs(config) {
        let (id, _, _) = load_spec(uow, spec).await?;
        if !has_privilege(g, creator, (AuthzKind::Function, id), "EXECUTE").await? {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: {creator} does not have EXECUTE on feature spec {spec}."
            )));
        }
    }
    Ok(())
}

impl AiService {
    /// Deny unless the endpoint's creator holds `privilege` on `on`.
    async fn creator_holds(
        &self,
        e: &ServingEndpoint,
        tenant: lake_kernel::domain::Tenant,
        (kind, id, name): (AuthzKind, Uuid, &str),
        privilege: &str,
    ) -> AppResult<()> {
        let relation = privilege_relation(kind, privilege)?;
        if self.holds(tenant, &e.creator, relation, (kind, id)).await? {
            return Ok(());
        }
        Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: the endpoint's creator {} does not have {privilege} on {} {name}.",
            e.creator,
            kind.as_str()
        )))
    }

    /// The feature spec served entity `entity` of endpoint `endpoint`
    /// serves, for a caller with CAN_QUERY, checked as the creator.
    pub async fn feature_session(
        &self,
        caller: TokenCaller,
        endpoint: &str,
        entity: &str,
    ) -> AppResult<FeatureSession> {
        let tenant = caller.tenant;
        let mut uow = self.core.begin(tenant).await?;
        let principal = Self::token_principal(uow.as_mut(), &caller).await?;
        let e = load_endpoint(uow.as_mut(), endpoint).await?;
        let query = ServingLevel::CanQuery.check_relation();
        if !self
            .holds(
                tenant,
                &principal,
                query,
                (AuthzKind::ServingEndpoint, e.id),
            )
            .await?
        {
            return Err(AppError::PermissionDenied(NO_QUERY.into()));
        }
        let served = e
            .config
            .served_entities
            .iter()
            .find(|s| s.name == entity)
            .ok_or_else(|| precondition(format!("{endpoint} has no served entity {entity}")))?;
        let Ok(EntityTarget::FeatureSpec { spec }) = served.target() else {
            return Err(precondition(format!(
                "served entity {entity} does not serve a feature spec"
            )));
        };
        let spec = spec.to_string();
        let (spec_id, lookups, functions) = load_spec(uow.as_mut(), &spec).await?;
        self.creator_holds(&e, tenant, (AuthzKind::Function, spec_id, &spec), "EXECUTE")
            .await?;
        let mut out = FeatureSession {
            principal,
            endpoint_id: e.id,
            served_entity: entity.to_string(),
            spec,
            lookups: Vec::with_capacity(lookups.len()),
            functions: Vec::with_capacity(functions.len()),
        };
        for l in lookups {
            out.lookups
                .push(self.lookup_session(uow.as_mut(), &e, tenant, l).await?);
        }
        for f in functions {
            out.functions
                .push(self.function_session(uow.as_mut(), &e, tenant, f).await?);
        }
        Ok(out)
    }

    async fn lookup_session(
        &self,
        uow: &mut dyn UnitOfWork,
        e: &ServingEndpoint,
        tenant: lake_kernel::domain::Tenant,
        l: FeatureLookup,
    ) -> AppResult<LookupSession> {
        let t = uow
            .tables()
            .table_by_id(l.table_id)
            .await?
            .ok_or_else(|| precondition(format!("feature table {} was dropped", l.table)))?;
        let name = t.full_name();
        self.creator_holds(e, tenant, (AuthzKind::Table, t.id, &name), "SELECT")
            .await?;
        let keys = primary_keys(&t.properties)
            .ok_or_else(|| precondition(format!("{name} is no longer a feature table")))?;
        let synced = uow.oltp().online_table(t.id).await?.ok_or_else(|| {
            precondition(format!(
                "feature table {name} has no online table in this workspace; publish it online"
            ))
        })?;
        if synced.synced_snapshot_id.is_none() {
            return Err(precondition(format!(
                "the online table of {name} has no copy yet"
            )));
        }
        let instance = uow
            .oltp()
            .instance(synced.instance_id)
            .await?
            .ok_or_else(|| precondition(format!("the online table of {name} lost its instance")))?;
        Ok(LookupSession {
            table: name,
            database: instance.database(),
            pg_table: synced.target_table,
            primary_keys: keys,
            lookup_key: l.lookup_key,
            features: l.features,
            rename: l.rename,
            synced_snapshot_id: synced.synced_snapshot_id,
            synced_at: synced.synced_at.map(|t| t.timestamp_millis()),
        })
    }

    async fn function_session(
        &self,
        uow: &mut dyn UnitOfWork,
        e: &ServingEndpoint,
        tenant: lake_kernel::domain::Tenant,
        f: OnDemandFeature,
    ) -> AppResult<FunctionSession> {
        let (o, _) = resolve_object(uow, SecurableKind::Function, &f.function).await?;
        if o.id != f.function_id {
            return Err(precondition(format!(
                "function {} was replaced after the feature spec was created",
                f.function
            )));
        }
        self.creator_holds(
            e,
            tenant,
            (AuthzKind::Function, o.id, &f.function),
            "EXECUTE",
        )
        .await?;
        let ObjectSpec::Function {
            input_params,
            data_type,
            routine_definition,
        } = o.spec
        else {
            return Err(precondition(format!(
                "{} is not a SQL function",
                f.function
            )));
        };
        Ok(FunctionSession {
            function: f.function,
            params: input_params,
            data_type,
            definition: routine_definition,
            bindings: f.bindings,
            output_name: f.output_name,
        })
    }
}
