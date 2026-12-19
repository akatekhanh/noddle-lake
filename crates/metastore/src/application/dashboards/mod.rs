//! Dashboards (business-spec dashboards, workspace_objects dashboard): CRUD
//! and publish here; the caller's level and the ACL through the permissions
//! API in `acl`. Only the definition (M1) is kept: dataset queries go from
//! the browser to the query gateway as the viewer (data_paths
//! dashboard_query), so no row a dashboard shows reaches this service.

pub(crate) mod acl;

use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Core;
use crate::domain::compute::{ComputeKind, ComputeLevel};
use crate::domain::dashboards::{Dashboard, DashboardKey, DashboardLevel, Definition};
use crate::domain::workflow::CronSchedule;
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, OperationChecks, Question};
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

/// Server maximum page size of listDashboards.
pub const MAX_DASHBOARDS: usize = 200;

/// operationId -> x-authz of the dashboard operations (openapi tag
/// dashboards); application::authz chains them into its tables.
pub const DASHBOARD_OPERATION_CHECKS: OperationChecks = &[
    ("listDashboards", &["check workspace MEMBER"]),
    ("createDashboard", &["check workspace MEMBER"]),
    ("getDashboard", &["check dashboard CAN_VIEW"]),
    ("updateDashboard", &["check dashboard CAN_EDIT"]),
    ("deleteDashboard", &["check dashboard CAN_MANAGE"]),
    ("publishDashboard", &["check dashboard CAN_EDIT"]),
];

/// A dashboard as one caller sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct DashboardView {
    pub dashboard: Dashboard,
    /// The caller's level (workspace admins hold CAN_MANAGE on every one).
    pub caller_level: Option<DashboardLevel>,
    /// The published schedule's next slot (None when none, paused or unpublished).
    pub next_refresh_at: Option<DateTime<Utc>>,
}

impl DashboardView {
    /// The draft, for CAN_RUN and above only.
    pub fn visible_draft(&self) -> Option<&Definition> {
        self.caller_level
            .is_some_and(DashboardLevel::sees_draft)
            .then_some(&self.dashboard.draft)
    }

    /// The title this caller sees.
    pub fn title(&self) -> &str {
        self.dashboard.title_for(self.caller_level)
    }
}

#[derive(Clone)]
pub struct DashboardService {
    core: Arc<Core>,
}

fn missing(id: &str) -> AppError {
    AppError::not_found(Missing::Object("dashboard"), id)
}

/// The dashboard `id` of the calling workspace.
pub(crate) async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Dashboard> {
    let uuid = Uuid::parse_str(id).map_err(|_| missing(id))?;
    uow.dashboards().get(uuid).await?.ok_or_else(|| missing(id))
}

/// A warehouse the editor names: a SQL warehouse of the workspace they
/// hold CAN_USE on (asked as the caller, like a workflow task's compute).
async fn warehouse_usable(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    id: Uuid,
) -> AppResult<()> {
    let refused = |why: &str| {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: warehouse {id} {why}; pick a SQL warehouse you can use"
        ))
    };
    let Some(c) = uow.computes().get(id).await? else {
        return Err(refused("is not a compute of this workspace"));
    };
    if c.kind != ComputeKind::SqlWarehouse {
        return Err(refused("is not a SQL warehouse"));
    }
    let q = Question::new(
        ComputeLevel::CanUse.check_relation(),
        AuthzKind::Compute,
        c.id,
    );
    if g.explain(&p.name, &[q]).await?.first() != Some(&true) {
        return Err(refused("is one you do not have CAN_USE on"));
    }
    Ok(())
}

impl DashboardService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        DashboardService { core }
    }

    /// The checks a definition needs beyond its own rules: a known refresh
    /// timezone, and the warehouse when it is new to this dashboard.
    async fn check_definition(
        &self,
        (g, uow, p): (&Guard<'_>, &mut dyn UnitOfWork, &Principal),
        d: &Definition,
        previous: Option<&Definition>,
    ) -> AppResult<()> {
        if let Some(r) = &d.refresh {
            self.core.deps.zones.zone(&r.timezone)?;
        }
        if let Some(w) = d.warehouse_id
            && previous.and_then(|p| p.warehouse_id) != Some(w)
        {
            warehouse_usable(g, uow, p, w).await?;
        }
        Ok(())
    }

    /// The published schedule's next slot.
    fn next_refresh_at(&self, d: &Dashboard) -> Option<DateTime<Utc>> {
        let r = d.published.as_ref()?.definition.refresh.as_ref()?;
        if r.paused {
            return None;
        }
        let zone = self.core.deps.zones.zone(&r.timezone).ok()?;
        let cron = CronSchedule::parse(&r.cron).ok()?;
        cron.next_after(self.core.now(), zone.as_ref())
    }

    async fn view(&self, g: &Guard<'_>, dashboard: Dashboard) -> AppResult<DashboardView> {
        let caller_level = acl::level_of(g, &dashboard).await?;
        Ok(DashboardView {
            next_refresh_at: self.next_refresh_at(&dashboard),
            caller_level,
            dashboard,
        })
    }

    /// Dashboards of the calling workspace the caller holds CAN_VIEW on, by title.
    pub async fn list(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<DashboardView>, Option<String>)> {
        let g = self.core.guard("listDashboards", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_DASHBOARDS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let after = cur.after().map(DashboardKey::decode).transpose()?;
            let batch = uow.dashboards().list(after.as_ref(), n).await?;
            let levels = acl::levels(&g, &batch).await?;
            let shown: Vec<bool> = levels.iter().map(Option::is_some).collect();
            let rows: Vec<(Dashboard, Option<DashboardLevel>)> =
                batch.into_iter().zip(levels).collect();
            cur.absorb(rows, shown, n, |(d, _)| DashboardKey::of(d).encode());
        }
        let (rows, next) = cur.finish();
        let views = rows
            .into_iter()
            .map(|(dashboard, caller_level)| DashboardView {
                next_refresh_at: self.next_refresh_at(&dashboard),
                caller_level,
                dashboard,
            })
            .collect();
        Ok((views, next))
    }

    /// The caller becomes IS_OWNER; nothing is published yet.
    pub async fn create(&self, p: &Principal, raw: serde_json::Value) -> AppResult<DashboardView> {
        let g = self.core.guard("createDashboard", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let draft = Definition::parse(raw)?;
        let mut uow = self.core.begin(p.tenant).await?;
        self.check_definition((&g, uow.as_mut(), p), &draft, None)
            .await?;
        let now = self.core.now();
        let d = Dashboard {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            owner: p.name.clone(),
            draft,
            published: None,
            created_at: now,
            created_by: p.name.clone(),
            updated_at: now,
            updated_by: p.name.clone(),
        };
        uow.dashboards().insert(&d).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Dashboard, d.id)),
                TupleOp::Write(RelationTuple::workspace(
                    AuthzKind::Dashboard,
                    d.id,
                    d.workspace_id,
                )),
            ])
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(DashboardView {
            next_refresh_at: None,
            caller_level: Some(DashboardLevel::IsOwner),
            dashboard: d,
        })
    }

    /// A caller without CAN_VIEW gets NOT_FOUND (it is never listed either).
    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<DashboardView> {
        let g = self.core.guard("getDashboard", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let d = load(uow.as_mut(), id).await?;
        match g
            .check("check dashboard CAN_VIEW", AuthzKind::Dashboard, d.id)
            .await
        {
            Err(AppError::PermissionDenied(_)) => return Err(missing(id)),
            other => other?,
        }
        self.view(&g, d).await
    }

    /// Replaces the draft (CAN_EDIT); the published version stays.
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        raw: serde_json::Value,
    ) -> AppResult<DashboardView> {
        let g = self.core.guard("updateDashboard", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut d = load(uow.as_mut(), id).await?;
        g.check("check dashboard CAN_EDIT", AuthzKind::Dashboard, d.id)
            .await?;
        let draft = Definition::parse(raw)?;
        self.check_definition((&g, uow.as_mut(), p), &draft, Some(&d.draft))
            .await?;
        d.draft = draft;
        d.updated_at = self.core.now();
        d.updated_by = p.name.clone();
        uow.dashboards().update(&d).await?;
        self.core.commit(uow, p.tenant).await?;
        self.view(&g, d).await
    }

    /// Copies the draft into the published version (CAN_EDIT), after
    /// checking it again.
    pub async fn publish(&self, p: &Principal, id: &str) -> AppResult<DashboardView> {
        let g = self.core.guard("publishDashboard", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut d = load(uow.as_mut(), id).await?;
        g.check("check dashboard CAN_EDIT", AuthzKind::Dashboard, d.id)
            .await?;
        d.draft.validate()?;
        let previous = d.published.as_ref().map(|x| x.definition.clone());
        self.check_definition((&g, uow.as_mut(), p), &d.draft, previous.as_ref())
            .await?;
        d.publish(&p.name, self.core.now());
        uow.dashboards().update(&d).await?;
        self.core.commit(uow, p.tenant).await?;
        self.view(&g, d).await
    }

    /// Deletes the dashboard and its ACL (CAN_MANAGE).
    pub async fn delete(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteDashboard", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let d = load(uow.as_mut(), id).await?;
        g.check("check dashboard CAN_MANAGE", AuthzKind::Dashboard, d.id)
            .await?;
        let mut ops = acl::revoke_all(uow.as_mut(), d.id).await?;
        ops.push(TupleOp::Delete(RelationTuple::owner(
            &d.owner,
            AuthzKind::Dashboard,
            d.id,
        )));
        ops.push(TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::Dashboard,
            d.id,
            d.workspace_id,
        )));
        uow.outbox().enqueue(&ops).await?;
        uow.dashboards().delete(d.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(())
    }
}
