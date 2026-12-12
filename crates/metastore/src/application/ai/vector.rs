//! Vector search (business-spec ai.vector_search): endpoints that host
//! indexes, and indexes - catalog tables built from a source table by
//! `vector_sync` jobs. Creating an index needs CAN_USE on its endpoint (the
//! declared check) and, asked of the caller, CREATE TABLE on the target
//! schema, SELECT on the source and CAN_QUERY on the embedding endpoint
//! (openapi createVectorIndex.description). A source with a row filter or
//! column mask is refused: the index would copy rows the policy hides.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::super::jobs::{DEFAULT_MAX_ATTEMPTS, enqueue_as};
use super::{AiService, has_privilege, holds, load_endpoint};
use crate::domain::ai::index::{check_source, current_fields, index_schema};
use crate::domain::ai::{
    EmbeddingSource, IndexStatus, ServingLevel, SyncMode, VectorEndpoint, VectorEndpointView,
    VectorIndex, VectorLevel,
};
use crate::domain::{JobKind, JobStatus};
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::{CreateTable, IcebergService};
use lake_catalog::application::resolve;
use lake_catalog::domain::{Table, TableFullName};
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

/// business-spec ai.vector_search: an index never copies policy-protected rows.
pub const POLICY_SOURCE: &str =
    "INVALID_PARAMETER_VALUE: an index on a table with a row filter or column mask is refused.";

/// createVectorIndex, as received.
#[derive(Clone, Debug, Default)]
pub struct CreateVectorIndex {
    pub name: String,
    pub endpoint_name: String,
    pub source_table: String,
    pub primary_key: String,
    pub embedding_source_column: String,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<i64>,
    pub sync: Option<String>,
}

/// An index with its status as the caller sees it (a failed sync shows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexView {
    pub index: VectorIndex,
    pub status: IndexStatus,
}

/// The table's current snapshot, if it has one.
pub(super) fn snapshot_of(t: &Table) -> Option<i64> {
    t.metadata
        .as_ref()
        .and_then(|m| m.get("current-snapshot-id"))
        .and_then(Value::as_i64)
        .filter(|id| *id >= 0)
}

async fn load_vector_endpoint(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<VectorEndpoint> {
    uow.ai()
        .vector_endpoint_by_name(name)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Object("vector search endpoint"), name))
}

pub(super) async fn load_index(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<VectorIndex> {
    uow.ai()
        .index_by_name(name)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Object("vector index"), name))
}

async fn table(uow: &mut dyn UnitOfWork, id: Uuid, name: &str) -> AppResult<Table> {
    uow.tables()
        .table_by_id(id)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::Table, name))
}

/// The index's status with its last sync job taken into account.
async fn index_view(uow: &mut dyn UnitOfWork, index: VectorIndex) -> AppResult<IndexView> {
    let failed = match index.last_job_id {
        Some(id) => uow
            .jobs()
            .get(id)
            .await?
            .is_some_and(|j| matches!(j.status, JobStatus::Failed | JobStatus::Cancelled)),
        None => false,
    };
    Ok(IndexView {
        status: index.status.with_job(failed),
        index,
    })
}

fn endpoint_tuples(e: &VectorEndpoint) -> [RelationTuple; 2] {
    [
        RelationTuple::owner(&e.creator, AuthzKind::VectorSearchEndpoint, e.id),
        RelationTuple::workspace(AuthzKind::VectorSearchEndpoint, e.id, e.workspace_id),
    ]
}

/// The caller's level on each vector endpoint.
async fn vector_views(
    g: &Guard<'_>,
    rows: Vec<(VectorEndpoint, i64)>,
) -> AppResult<Vec<VectorEndpointView>> {
    const ASKED: [VectorLevel; 2] = [VectorLevel::CanManage, VectorLevel::CanUse];
    let mut questions = Vec::with_capacity(rows.len() * ASKED.len());
    for (e, _) in &rows {
        for level in ASKED {
            questions.push(Question::new(
                level.check_relation(),
                AuthzKind::VectorSearchEndpoint,
                e.id,
            ));
        }
    }
    let answers = holds(g, &g.principal().name, &questions).await?;
    let mut out = Vec::with_capacity(rows.len());
    for ((endpoint, index_count), a) in rows.into_iter().zip(answers.chunks(ASKED.len())) {
        let at = |i: usize| a.get(i).copied().unwrap_or(false);
        out.push(VectorEndpointView {
            caller_level: VectorLevel::highest(at(0), at(1)),
            endpoint,
            index_count,
        });
    }
    Ok(out)
}

/// The vector_sync job's payload: it names the index and pins the snapshot;
/// everything else is rebuilt at claim time (`sync::rebuild`).
pub(super) fn sync_payload(index: &VectorIndex, catalog: &str, snapshot_id: i64) -> Value {
    json!({
        "index_id": index.id.to_string(),
        "catalog": catalog,
        "source_table": index.source_table,
        "snapshot_id": snapshot_id,
    })
}

/// What the caller must hold besides CAN_USE, asked of the authorizer.
async fn require_caller_rights(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    req: &CreateVectorIndex,
    (source, schema): (Uuid, Uuid),
) -> AppResult<()> {
    let me = g.principal().name.clone();
    if !has_privilege(g, &me, (AuthzKind::Table, source), "SELECT").await? {
        return Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: you do not have SELECT on the source table.".into(),
        ));
    }
    if !has_privilege(g, &me, (AuthzKind::Schema, schema), "CREATE TABLE").await? {
        return Err(AppError::PermissionDenied(
            "PERMISSION_DENIED: you do not have CREATE TABLE on the index's schema.".into(),
        ));
    }
    if let Some(name) = req.embedding_endpoint.as_deref().filter(|n| !n.is_empty()) {
        let e = load_endpoint(uow, name).await?;
        let question = Question::new(
            ServingLevel::CanQuery.check_relation(),
            AuthzKind::ServingEndpoint,
            e.id,
        );
        if holds(g, &me, &[question]).await?.first() != Some(&true) {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have CAN_QUERY on serving endpoint {name}."
            )));
        }
    }
    Ok(())
}

/// The empty index table, owned by the caller.
async fn create_index_table(
    iceberg: &IcebergService,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    target: &TableFullName,
    (index_id, schema): (Uuid, Value),
) -> AppResult<(Table, Vec<TupleOp>)> {
    let (c, s) = resolve::schema(uow, target.catalog.as_str(), target.schema.as_str()).await?;
    let schema = serde_json::from_value(schema)
        .map_err(|e| AppError::internal(format!("index schema: {e}")))?;
    let properties = BTreeMap::from([
        ("noddle.vector_index".to_string(), index_id.to_string()),
        (
            "comment".to_string(),
            "Vector index (embedding is a JSON array of numbers).".to_string(),
        ),
    ]);
    let req = CreateTable {
        name: target.table.to_string(),
        location: None,
        schema,
        partition_spec: None,
        write_order: None,
        stage_create: false,
        properties,
    };
    iceberg.create_in(uow, p, (&c, &s), req).await
}

impl AiService {
    pub async fn list_vector_endpoints(&self, p: &Principal) -> AppResult<Vec<VectorEndpointView>> {
        let g = self.core.guard("listVectorSearchEndpoints", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let rows = uow.ai().vector_endpoints().await?;
        drop(uow);
        let views = vector_views(&g, rows).await?;
        Ok(views
            .into_iter()
            .filter(|v| v.caller_level.is_some())
            .collect())
    }

    /// Record a vector endpoint; the caller manages it.
    pub async fn create_vector_endpoint(
        &self,
        p: &Principal,
        name: &str,
    ) -> AppResult<VectorEndpointView> {
        let g = self.core.guard("createVectorSearchEndpoint", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        crate::domain::ai::config::check_name("vector search endpoint", name)?;
        let endpoint = VectorEndpoint {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            name: name.to_string(),
            creator: p.name.clone(),
            created_at: self.core.now(),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        uow.ai().insert_vector_endpoint(&endpoint).await?;
        let ops: Vec<TupleOp> = endpoint_tuples(&endpoint)
            .into_iter()
            .map(TupleOp::Write)
            .collect();
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(VectorEndpointView {
            endpoint,
            index_count: 0,
            caller_level: Some(VectorLevel::CanManage),
        })
    }

    /// Delete a vector endpoint with its indexes and their tables.
    pub async fn delete_vector_endpoint(&self, p: &Principal, name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteVectorSearchEndpoint", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let e = load_vector_endpoint(uow.as_mut(), name).await?;
        g.check(
            "check vector_search_endpoint CAN_MANAGE",
            AuthzKind::VectorSearchEndpoint,
            e.id,
        )
        .await?;
        let mut ops: Vec<TupleOp> = endpoint_tuples(&e)
            .into_iter()
            .map(TupleOp::Delete)
            .collect();
        let on = object(AuthzKind::VectorSearchEndpoint, e.id);
        for (_, level, subject) in uow.ai().vector_endpoint_acl(e.id).await? {
            ops.push(TupleOp::Delete(RelationTuple::new(
                subject,
                level.grant_relation(),
                on.clone(),
            )));
        }
        for index in uow.ai().indexes_of(e.id).await? {
            ops.extend(drop_index(uow.as_mut(), &index).await?);
        }
        uow.ai().delete_vector_endpoint(e.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// Create the index table, record the index and queue its first sync.
    pub async fn create_index(
        &self,
        p: &Principal,
        req: CreateVectorIndex,
    ) -> AppResult<IndexView> {
        let g = self.core.guard("createVectorIndex", p).await?;
        let target = TableFullName::parse(&req.name)?;
        let source_name = TableFullName::parse(&req.source_table)?;
        let sync = SyncMode::parse(req.sync.as_deref())?;
        let embedding =
            EmbeddingSource::parse(req.embedding_endpoint.as_deref(), req.embedding_dimension)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let endpoint = load_vector_endpoint(uow.as_mut(), &req.endpoint_name).await?;
        g.check(
            "check vector_search_endpoint CAN_USE",
            AuthzKind::VectorSearchEndpoint,
            endpoint.id,
        )
        .await?;
        let (_, _, source) = resolve::table_by_name(uow.as_mut(), &source_name, false).await?;
        let (_, schema) = resolve::schema(
            uow.as_mut(),
            target.catalog.as_str(),
            target.schema.as_str(),
        )
        .await?;
        require_caller_rights(&g, uow.as_mut(), &req, (source.id, schema.id)).await?;
        check_index_source(uow.as_mut(), &source, &req, &embedding).await?;
        let mut index = self.new_index(p, &req, (&endpoint, &source), (embedding, sync));
        let schema_json = index_schema(&index.primary_key, index.text_column());
        let (index_table, ops) = create_index_table(
            &self.iceberg,
            uow.as_mut(),
            p,
            &target,
            (index.id, schema_json),
        )
        .await?;
        index.table_id = index_table.id;
        index.name = index_table.full_name();
        if let Some(snapshot) = snapshot_of(&source) {
            let payload = sync_payload(&index, target.catalog.as_str(), snapshot);
            let job = enqueue_as(
                &self.core,
                uow.as_mut(),
                p,
                None,
                (JobKind::VectorSync, payload, DEFAULT_MAX_ATTEMPTS),
            )
            .await?;
            index.last_job_id = Some(job.id);
        } else {
            index.status = IndexStatus::Online;
        }
        uow.ai().insert_index(&index).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(IndexView {
            status: index.status,
            index,
        })
    }

    fn new_index(
        &self,
        p: &Principal,
        req: &CreateVectorIndex,
        (endpoint, source): (&VectorEndpoint, &Table),
        (embedding, sync): (EmbeddingSource, SyncMode),
    ) -> VectorIndex {
        VectorIndex {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            endpoint_id: endpoint.id,
            endpoint_name: endpoint.name.clone(),
            name: req.name.clone(),
            table_id: Uuid::nil(),
            source_table: source.full_name(),
            source_table_id: source.id,
            primary_key: req.primary_key.clone(),
            source_column: req.embedding_source_column.clone(),
            embedding,
            sync,
            creator: p.name.clone(),
            status: IndexStatus::Provisioning,
            indexed_rows: 0,
            last_synced_snapshot: None,
            last_job_id: None,
            created_at: self.core.now(),
        }
    }

    /// Indexes the caller can SELECT, optionally of one vector endpoint.
    pub async fn list_indexes(
        &self,
        p: &Principal,
        endpoint: Option<&str>,
    ) -> AppResult<Vec<IndexView>> {
        let g = self.core.guard("listVectorIndexes", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut rows = uow.ai().indexes().await?;
        if let Some(name) = endpoint.filter(|n| !n.is_empty()) {
            let e = load_vector_endpoint(uow.as_mut(), name).await?;
            rows.retain(|i| i.endpoint_id == e.id);
        }
        let ids: Vec<Uuid> = rows.iter().map(|i| i.table_id).collect();
        let visible = g
            .filter("filter table SELECT", AuthzKind::Table, &ids)
            .await?;
        let mut out = Vec::new();
        for (index, ok) in rows.into_iter().zip(visible) {
            if ok {
                out.push(index_view(uow.as_mut(), index).await?);
            }
        }
        Ok(out)
    }

    pub async fn get_index(&self, p: &Principal, name: &str) -> AppResult<IndexView> {
        let g = self.core.guard("getVectorIndex", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let index = load_index(uow.as_mut(), name).await?;
        g.check("check table SELECT", AuthzKind::Table, index.table_id)
            .await?;
        index_view(uow.as_mut(), index).await
    }

    /// Drop the index and its table.
    pub async fn delete_index(&self, p: &Principal, name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteVectorIndex", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let index = load_index(uow.as_mut(), name).await?;
        g.check("check table MANAGE", AuthzKind::Table, index.table_id)
            .await?;
        let ops = drop_index(uow.as_mut(), &index).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// Queue a sync at the source's current snapshot, run as the index's
    /// creator; the source is re-checked for policies.
    pub async fn sync_index(&self, p: &Principal, name: &str) -> AppResult<IndexView> {
        let g = self.core.guard("syncVectorIndex", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut index = load_index(uow.as_mut(), name).await?;
        g.check("check table MANAGE", AuthzKind::Table, index.table_id)
            .await?;
        let source = table(uow.as_mut(), index.source_table_id, &index.source_table).await?;
        if !uow.policies().table_policies(source.id).await?.is_empty() {
            return Err(AppError::InvalidParameter(POLICY_SOURCE.into()));
        }
        let snapshot = snapshot_of(&source).ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: table {} has no snapshot to index yet",
                source.full_name()
            ))
        })?;
        super::continuous::queue_sync(&self.core, uow.as_mut(), p, &mut index, snapshot).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(IndexView {
            status: index.status,
            index,
        })
    }
}

/// The source has no row filter or column mask, and its key and embedding
/// columns fit the index.
async fn check_index_source(
    uow: &mut dyn UnitOfWork,
    source: &Table,
    req: &CreateVectorIndex,
    embedding: &EmbeddingSource,
) -> AppResult<()> {
    if !uow.policies().table_policies(source.id).await?.is_empty() {
        return Err(AppError::InvalidParameter(POLICY_SOURCE.into()));
    }
    let fields = current_fields(source.metadata.as_ref().unwrap_or(&Value::Null));
    check_source(
        &fields,
        &req.primary_key,
        &req.embedding_source_column,
        embedding,
    )?;
    Ok(())
}

/// Delete an index record and its table; the tuples to delete.
async fn drop_index(uow: &mut dyn UnitOfWork, index: &VectorIndex) -> AppResult<Vec<TupleOp>> {
    let mut ops = Vec::new();
    if let Some(t) = uow.tables().table_by_id(index.table_id).await? {
        ops = IcebergService::drop_in(uow, &t).await?;
    }
    uow.ai().delete_index(index.id).await?;
    Ok(ops)
}
