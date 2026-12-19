//! Metric views (business-spec metric_views, phase 15): create, read, list,
//! update, delete and validate. A metric view is a table entry with
//! table_type METRIC_VIEW (OpenFGA type table, so grants, ownership,
//! READ METADATA and listings work as for tables) plus its definition row.
//!
//! - create: CREATE TABLE on the schema and SELECT on every source the
//!   definition reads; the creator owns it.
//! - update: MANAGE (the owner holds it); a new definition also needs
//!   SELECT on every source it reads.
//! - delete: MANAGE.
//! - Queries run with the caller's rights: the query gateway expands them
//!   into SQL over the sources (`for_statement` hands it the definitions).

use std::sync::Arc;

use lake_kernel::application::authz::OperationChecks;
use lake_kernel::application::{AppError, AppResult, Guard, Missing, PageRequest};
use lake_kernel::domain::{AuthzKind, Name, Principal, RelationTuple, Tenant, TupleOp};

use super::access::{self, Target};
use super::browse::{Browsed, mark, mark_one};
use super::catalogs::{CatalogService, Surface, TablesPage};
use super::iceberg::IcebergService;
use super::{Core, foreign, resolve, system};
use crate::domain::metric_view::{
    MAX_COMMENT_CHARS, METRIC_VIEW_FORMAT, METRIC_VIEW_TYPE, Problem, Validated, validate,
};
use crate::domain::securable::Audit;
use crate::domain::{AccessPath, SecurableKind, Table, TableFullName, TableState};
use crate::ports::{CatalogUnitOfWork, StoredDefinition};

/// operationId -> x-authz of the metric view operations (openapi; merged
/// into the catalog's declarations by `access::declaration`).
pub const OPERATION_CHECKS: OperationChecks = &[
    (
        "listMetricViews",
        &["check schema READ METADATA", "filter table READ METADATA"],
    ),
    (
        "createMetricView",
        &["check schema CREATE TABLE", "check table SELECT"],
    ),
    ("validateMetricView", &["authenticated"]),
    ("getMetricView", &["check table READ METADATA"]),
    (
        "updateMetricView",
        &["check table MANAGE", "check table SELECT"],
    ),
    ("deleteMetricView", &["check table MANAGE"]),
];

/// Most tables one listMetricViews scans (pages of the schema's tables).
const MAX_SCANNED_PAGES: usize = 200;

/// A metric view: its table entry and its definition.
#[derive(Clone, Debug, PartialEq)]
pub struct MetricView {
    pub table: Table,
    pub definition: StoredDefinition,
}

#[derive(Clone, Debug, Default)]
pub struct CreateMetricView {
    pub catalog_name: String,
    pub schema_name: String,
    pub name: String,
    pub definition: String,
    pub comment: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateMetricView {
    pub definition: Option<String>,
    /// Some("") clears the comment.
    pub comment: Option<String>,
}

/// validateMetricView's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validation {
    pub problems: Vec<Problem>,
    pub validated: Option<Validated>,
}

/// A metric view a warehouse statement names (the query gateway's channel).
#[derive(Clone, Debug, PartialEq)]
pub struct StatementMetricView {
    /// `catalog.schema.name`, as asked.
    pub full_name: String,
    pub table_id: uuid::Uuid,
    pub definition: StoredDefinition,
}

#[derive(Clone)]
pub struct MetricViewService {
    core: Arc<Core>,
    catalogs: CatalogService,
}

/// A definition, or INVALID_PARAMETER_VALUE naming its first problem.
fn checked(yaml: &str) -> AppResult<Validated> {
    validate(yaml).map_err(|problems| {
        let first = problems.first().map_or_else(
            || "INVALID_PARAMETER_VALUE: the definition is not valid".to_string(),
            Problem::to_error_message,
        );
        AppError::invalid(first)
    })
}

fn checked_comment(comment: Option<&str>) -> AppResult<Option<String>> {
    let Some(c) = comment else {
        return Ok(None);
    };
    if c.chars().count() > MAX_COMMENT_CHARS {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: comment is longer than {MAX_COMMENT_CHARS} characters"
        )));
    }
    Ok(Some(c.to_string()).filter(|c| !c.is_empty()))
}

fn is_metric_view(t: &Table) -> bool {
    t.table_type == METRIC_VIEW_TYPE
}

/// The parent and owner tuples of a new table entry.
fn entry_tuples(t: &Table, owner: &str) -> [TupleOp; 2] {
    [
        TupleOp::Write(RelationTuple::parent(
            AuthzKind::Table,
            t.id,
            AuthzKind::Schema,
            t.schema_id,
        )),
        TupleOp::Write(RelationTuple::owner(owner, AuthzKind::Table, t.id)),
    ]
}

/// SELECT on every source (read_table), each resolved by name; a metric
/// view is never a source.
async fn require_sources(
    g: &Guard<'_>,
    uow: &mut dyn CatalogUnitOfWork,
    sources: &[String],
) -> AppResult<()> {
    for source in sources {
        let n = TableFullName::parse(source)?;
        let (_, _, t) = resolve::table_by_name(uow, &n, false).await?;
        access::require(
            g,
            AccessPath::ReadTable,
            Target::of(SecurableKind::Table, t.id),
        )
        .await?;
        if is_metric_view(&t) {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: {source} is a metric view; a metric view is never the source of another"
            )));
        }
    }
    Ok(())
}

impl MetricViewService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        let catalogs = CatalogService::new(core.clone());
        MetricViewService { core, catalogs }
    }

    /// validateMetricView: every problem, or the definition and its sources.
    pub async fn validate(&self, p: &Principal, yaml: &str) -> AppResult<Validation> {
        let g = self.core.guard("validateMetricView", p).await?;
        g.authenticated()?;
        Ok(match validate(yaml) {
            Ok(v) => Validation {
                problems: vec![],
                validated: Some(v),
            },
            Err(problems) => Validation {
                problems,
                validated: None,
            },
        })
    }

    /// createMetricView (AC-AI15-01).
    pub async fn create(&self, p: &Principal, req: CreateMetricView) -> AppResult<MetricView> {
        let g = self.core.guard("createMetricView", p).await?;
        system::ensure_writable(&req.catalog_name, p)?;
        let name = Name::parse(&req.name)?;
        let comment = checked_comment(req.comment.as_deref())?;
        let v = checked(&req.definition)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) = resolve::schema(uow.as_mut(), &req.catalog_name, &req.schema_name).await?;
        foreign::ensure_writable(&c)?;
        // CREATE TABLE as a view is created (no storage, so no EXTERNAL USE
        // SCHEMA as icebergCreateTable has for external creators).
        g.check("check schema CREATE TABLE", AuthzKind::Schema, s.id)
            .await?;
        require_sources(&g, uow.as_mut(), &v.sources).await?;
        if uow
            .tables()
            .table_by_name(s.id, name.as_str(), true)
            .await?
            .is_some()
        {
            return Err(AppError::AlreadyExists(format!(
                "table {}.{}.{name} already exists",
                c.name, s.name
            )));
        }
        let table = Table {
            id: self.core.new_id(),
            schema_id: s.id,
            catalog_id: c.id,
            catalog_name: c.name.clone(),
            schema_name: s.name.clone(),
            name: name.to_string(),
            table_type: METRIC_VIEW_TYPE.into(),
            data_source_format: METRIC_VIEW_FORMAT.into(),
            storage_location: String::new(),
            comment,
            properties: Default::default(),
            state: TableState::Active,
            metadata_location: None,
            metadata: None,
            version: 0,
            audit: Audit::new(&p.name, self.core.now()),
        };
        let definition = StoredDefinition {
            table_id: table.id,
            yaml: req.definition,
            spec: v.spec,
            sources: v.sources,
        };
        uow.tables().insert_table(&table).await?;
        uow.metric_views().put_definition(&definition).await?;
        uow.outbox().enqueue(&entry_tuples(&table, &p.name)).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(MetricView { table, definition })
    }

    /// The metric view's table entry and definition; NOT_FOUND when the
    /// name is another kind of table.
    async fn load(
        uow: &mut dyn CatalogUnitOfWork,
        full_name: &str,
    ) -> AppResult<(Table, StoredDefinition)> {
        let n = TableFullName::parse(full_name)?;
        let (_, _, t) = resolve::table_by_name(uow, &n, false).await?;
        let not_one = || AppError::not_found(Missing::Table, format!("metric view {full_name}"));
        if !is_metric_view(&t) {
            return Err(not_one());
        }
        let d = uow
            .metric_views()
            .definition(t.id)
            .await?
            .ok_or_else(not_one)?;
        Ok((t, d))
    }

    /// getMetricView: READ METADATA, else NOT_FOUND as getTable.
    pub async fn get(&self, p: &Principal, full_name: &str) -> AppResult<Browsed<MetricView>> {
        let g = self.core.guard("getMetricView", p).await?;
        let t = self.catalogs.table_in(&g, full_name).await?;
        if !is_metric_view(&t) {
            return Err(AppError::not_found(
                Missing::Table,
                format!("metric view {full_name}"),
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let definition = uow.metric_views().definition(t.id).await?;
        drop(uow);
        let definition = definition.ok_or_else(|| {
            AppError::not_found(Missing::Table, format!("metric view {full_name}"))
        })?;
        let id = t.id;
        let view = MetricView {
            table: t,
            definition,
        };
        mark_one(&g, SecurableKind::Table, view, id).await
    }

    /// listMetricViews: the schema's metric views the caller may see.
    pub async fn list(
        &self,
        p: &Principal,
        catalog: &str,
        schema: &str,
    ) -> AppResult<Vec<Browsed<MetricView>>> {
        let g = self.core.guard("listMetricViews", p).await?;
        let mut tables = Vec::new();
        let mut token = None;
        for _ in 0..MAX_SCANNED_PAGES {
            let req = TablesPage {
                op: "listMetricViews",
                surface: Surface::UnityCatalog,
                catalog,
                schema,
                page: PageRequest {
                    max_results: None,
                    page_token: token,
                },
                server_max: super::catalogs::MAX_TABLES,
            };
            let (page, next) = self.catalogs.tables_in(&g, req).await?;
            tables.extend(page.into_iter().filter(is_metric_view));
            token = next;
            if token.is_none() {
                break;
            }
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let mut views = Vec::with_capacity(tables.len());
        for table in tables {
            if let Some(definition) = uow.metric_views().definition(table.id).await? {
                views.push(MetricView { table, definition });
            }
        }
        drop(uow);
        mark(&g, SecurableKind::Table, views, |v| v.table.id).await
    }

    /// updateMetricView (AC-AI15-04).
    pub async fn update(
        &self,
        p: &Principal,
        full_name: &str,
        req: UpdateMetricView,
    ) -> AppResult<MetricView> {
        let g = self.core.guard("updateMetricView", p).await?;
        if req.definition.is_none() && req.comment.is_none() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: give a definition, a comment or both",
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let (mut table, mut definition) = Self::load(uow.as_mut(), full_name).await?;
        system::ensure_writable(&table.catalog_name, p)?;
        let target = Target::of(SecurableKind::Table, table.id);
        access::require(&g, AccessPath::Manage, target).await?;
        if let Some(yaml) = req.definition {
            let v = checked(&yaml)?;
            require_sources(&g, uow.as_mut(), &v.sources).await?;
            definition = StoredDefinition {
                table_id: table.id,
                yaml,
                spec: v.spec,
                sources: v.sources,
            };
            uow.metric_views().put_definition(&definition).await?;
        }
        if req.comment.is_some() {
            table.comment = checked_comment(req.comment.as_deref())?;
        }
        uow.metric_views()
            .touch_entry(table.id, table.comment.as_deref(), &p.name)
            .await?;
        self.core.commit(uow, p.tenant).await?;
        table.audit.updated_at = Some(self.core.now());
        table.audit.updated_by = Some(p.name.clone());
        Ok(MetricView { table, definition })
    }

    /// deleteMetricView: MANAGE; the entry, its definition, grants and tuples.
    pub async fn delete(&self, p: &Principal, full_name: &str) -> AppResult<()> {
        let g = self.core.guard("deleteMetricView", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (table, _) = Self::load(uow.as_mut(), full_name).await?;
        system::ensure_writable(&table.catalog_name, p)?;
        let target = Target::of(SecurableKind::Table, table.id);
        access::require(&g, AccessPath::Manage, target).await?;
        uow.metric_views().delete_definition(table.id).await?;
        let ops = IcebergService::drop_in(uow.as_mut(), &table).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// The metric views among a warehouse statement's tables
    /// (`catalog.schema.table`), for the query gateway's channel. No check
    /// here: the channel asks resolvePolicies whether the caller may SELECT
    /// each, and the gateway expands only those. Names that resolve to no
    /// table, or to another kind of table, are left out.
    pub async fn for_statement(
        &self,
        tenant: Tenant,
        names: &[String],
    ) -> AppResult<Vec<StatementMetricView>> {
        let mut uow = self.core.begin(tenant).await?;
        let mut out = Vec::new();
        for name in names {
            let Ok(n) = TableFullName::parse(name) else {
                continue;
            };
            let table = match resolve::table_by_name(uow.as_mut(), &n, false).await {
                Ok((_, _, t)) => t,
                Err(AppError::NotFound(..)) => continue,
                Err(e) => return Err(e),
            };
            if !is_metric_view(&table) {
                continue;
            }
            if let Some(definition) = uow.metric_views().definition(table.id).await? {
                out.push(StatementMetricView {
                    full_name: name.clone(),
                    table_id: table.id,
                    definition,
                });
            }
        }
        Ok(out)
    }
}
