//! Phase 13 inference tables of a serving endpoint (business-spec
//! ai.ai_gateway): enabling one creates `<prefix>_payload` and
//! `<prefix>_traces` as catalog tables owned by the endpoint's creator,
//! after checking that the caller may CREATE TABLE in the schema (an
//! explain question, like vector indexes: not the operation's declared
//! check). The AI gateway writes their rows in the data plane; the control
//! plane keeps only the table references and mints the write token.

use std::collections::BTreeMap;

use chrono::Duration;
use uuid::Uuid;

use super::{AiService, has_privilege};
use crate::domain::JobTokenClaims;
use crate::domain::ai::ServingEndpoint;
use crate::domain::ai::gateway::{InferenceKind, table_schema};
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::CreateTable;
use lake_catalog::application::resolve;
use lake_catalog::domain::{Catalog, Schema, Table};
use lake_kernel::application::authz::Guard;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal, Tenant, TupleOp};

/// What the AI gateway writes inference rows with: the current full names
/// of the tables (None once dropped) and a catalog token acting for the
/// endpoint's creator, who owns them. The token is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct InferenceWriter {
    pub payload_table: Option<String>,
    pub traces_table: Option<String>,
    pub catalog_token: String,
}

impl std::fmt::Debug for InferenceWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InferenceWriter")
            .field("payload_table", &self.payload_table)
            .field("traces_table", &self.traces_table)
            .finish_non_exhaustive()
    }
}

fn comment(kind: InferenceKind, endpoint: &str) -> String {
    match kind {
        InferenceKind::Payload => format!(
            "Inference table of serving endpoint {endpoint}: one row per request, written by the AI gateway."
        ),
        InferenceKind::Traces => format!(
            "Traces of serving endpoint {endpoint}: one row per OpenTelemetry span, written by the AI gateway."
        ),
    }
}

/// The stored table of `kind`, when it still exists under the expected name.
async fn kept(
    uow: &mut dyn UnitOfWork,
    id: Option<Uuid>,
    schema: &Schema,
    name: &str,
) -> AppResult<Option<Uuid>> {
    let Some(id) = id else { return Ok(None) };
    Ok(uow
        .tables()
        .table_by_id(id)
        .await?
        .filter(|t| t.schema_id == schema.id && t.name == name)
        .map(|t| t.id))
}

/// A table of that name made for this endpoint (adopted), or ALREADY_EXISTS.
fn adopt(t: &Table, kind: InferenceKind, endpoint: Uuid) -> AppResult<Uuid> {
    if t.properties.get(kind.property()) == Some(&endpoint.to_string()) {
        return Ok(t.id);
    }
    Err(AppError::AlreadyExists(format!(
        "ALREADY_EXISTS: table {} already exists and is not this endpoint's inference table",
        t.full_name()
    )))
}

impl AiService {
    /// Create or adopt the inference tables an enabled configuration names;
    /// record their ids on `e` and return the tuples of new tables.
    pub(super) async fn ensure_inference_tables(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn UnitOfWork,
        e: &mut ServingEndpoint,
        tenant: Tenant,
    ) -> AppResult<Vec<TupleOp>> {
        let Some(cfg) = e.config.inference_table.clone().filter(|t| t.enabled) else {
            return Ok(vec![]);
        };
        let (catalog, schema) = resolve::schema(uow, &cfg.catalog, &cfg.schema).await?;
        let mut ops = Vec::new();
        let mut checked = false;
        for (kind, name) in [
            (InferenceKind::Payload, cfg.payload_table()),
            (InferenceKind::Traces, cfg.traces_table()),
        ] {
            let stored = match kind {
                InferenceKind::Payload => e.tables.payload,
                InferenceKind::Traces => e.tables.traces,
            };
            let id = match kept(uow, stored, &schema, &name).await? {
                Some(id) => id,
                None => {
                    if !checked {
                        self.require_create_table(g, &schema).await?;
                        checked = true;
                    }
                    match uow.tables().table_by_name(schema.id, &name, false).await? {
                        Some(t) => adopt(&t, kind, e.id)?,
                        None => {
                            let (t, new_ops) = self
                                .create_inference_table(
                                    uow,
                                    (e, tenant),
                                    (&catalog, &schema),
                                    (kind, &name),
                                )
                                .await?;
                            ops.extend(new_ops);
                            t.id
                        }
                    }
                }
            };
            match kind {
                InferenceKind::Payload => e.tables.payload = Some(id),
                InferenceKind::Traces => e.tables.traces = Some(id),
            }
        }
        Ok(ops)
    }

    async fn require_create_table(&self, g: &Guard<'_>, schema: &Schema) -> AppResult<()> {
        let me = g.principal().name.clone();
        if has_privilege(g, &me, (AuthzKind::Schema, schema.id), "CREATE TABLE").await? {
            return Ok(());
        }
        Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: you do not have CREATE TABLE on schema {}.{}, where the inference table goes.",
            schema.catalog_name, schema.name
        )))
    }

    /// One empty inference table, owned by the endpoint's creator.
    async fn create_inference_table(
        &self,
        uow: &mut dyn UnitOfWork,
        (e, tenant): (&ServingEndpoint, Tenant),
        place: (&Catalog, &Schema),
        (kind, name): (InferenceKind, &str),
    ) -> AppResult<(Table, Vec<TupleOp>)> {
        let schema = serde_json::from_value(table_schema(kind))
            .map_err(|err| AppError::internal(format!("inference table schema: {err}")))?;
        let properties = BTreeMap::from([
            (kind.property().to_string(), e.id.to_string()),
            ("comment".to_string(), comment(kind, &e.name)),
        ]);
        let req = CreateTable {
            name: name.to_string(),
            location: None,
            schema,
            partition_spec: None,
            write_order: None,
            stage_create: false,
            properties,
        };
        let owner = Principal::new(e.creator.clone(), tenant, false);
        self.iceberg.create_in(uow, &owner, place, req).await
    }

    /// The writer of an endpoint whose inference table is enabled: current
    /// table names and a catalog token for its creator (None otherwise).
    pub(super) async fn inference_writer(
        &self,
        uow: &mut dyn UnitOfWork,
        tenant: Tenant,
        e: &ServingEndpoint,
        not_after: i64,
    ) -> AppResult<Option<InferenceWriter>> {
        if !e.config.inference_table.as_ref().is_some_and(|t| t.enabled) {
            return Ok(None);
        }
        let payload_table = table_name(uow, e.tables.payload).await?;
        let traces_table = table_name(uow, e.tables.traces).await?;
        if payload_table.is_none() && traces_table.is_none() {
            return Ok(None);
        }
        Ok(Some(InferenceWriter {
            payload_table,
            traces_table,
            catalog_token: self.catalog_token(&e.creator, tenant, not_after)?,
        }))
    }

    /// A short-lived catalog token acting for `principal`.
    pub(super) fn catalog_token(
        &self,
        principal: &str,
        tenant: Tenant,
        not_after: i64,
    ) -> AppResult<String> {
        let ttl = Duration::seconds(self.core.deps.settings.job_token_ttl_secs.max(60));
        let exp = (self.core.now() + ttl).timestamp().min(not_after);
        let claims = JobTokenClaims::new(principal, tenant, self.core.new_id(), exp);
        Ok(format!("job:{}", self.core.deps.tokens.sign_job(&claims)?))
    }
}

/// The current full name of a referenced table, if it still exists.
pub(super) async fn table_name(
    uow: &mut dyn UnitOfWork,
    id: Option<Uuid>,
) -> AppResult<Option<String>> {
    let Some(id) = id else { return Ok(None) };
    Ok(uow.tables().table_by_id(id).await?.map(|t| t.full_name()))
}
