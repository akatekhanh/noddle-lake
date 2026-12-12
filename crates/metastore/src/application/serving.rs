//! Serving control (CAP-SERVE, ADR-007): marts are lake tables copied into the
//! serving engine at a pinned snapshot by a `serve_copy` job; data tokens let
//! a browser call the query gateway directly (data_paths.dashboard_query).

use crate::domain::data_plane::PlaneUrls;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::Core;
use super::jobs::{DEFAULT_MAX_ATTEMPTS, enqueue};
use crate::domain::token::data_token_expiry;
use crate::domain::{DataTokenClaims, JobKind, Mart};
use crate::ports::UnitOfWork;
use lake_catalog::application::resolve;
use lake_catalog::domain::{Table, TableFullName};
use lake_kernel::application::PageRequest;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Name, Principal};

pub const MAX_MARTS: usize = 1000;

#[derive(Clone, Debug)]
pub struct CreateMart {
    /// Target table name in the serving engine.
    pub name: String,
    /// catalog.schema.table of the lake table.
    pub source_table: String,
}

#[derive(Clone, Debug)]
pub struct DataToken {
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub gateway_url: String,
    /// The AI gateway's URL; None when the account has no ai product.
    pub ai_gateway_url: Option<String>,
}

#[derive(Clone)]
pub struct ServingService {
    core: Arc<Core>,
}

/// The table's current Iceberg snapshot; a mart of an empty table has nothing to pin.
fn current_snapshot(t: &Table) -> AppResult<i64> {
    t.metadata
        .as_ref()
        .and_then(|m| m.get("current-snapshot-id"))
        .and_then(Value::as_i64)
        .filter(|id| *id >= 0)
        .ok_or_else(|| {
            AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: table {} has no snapshot to serve yet",
                t.full_name()
            ))
        })
}

fn copy_payload(mart: &Mart, t: &Table) -> Value {
    json!({
        "mart_id": mart.id.to_string(),
        "catalog": t.catalog_name,
        "source_table": t.full_name(),
        "snapshot_id": mart.snapshot_id,
        "target_table": mart.name,
        "target_database": Mart::target_database(mart.workspace_id),
    })
}

impl ServingService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        ServingService { core }
    }

    /// Record the mart and queue its first copy, pinned to the table's current snapshot.
    pub async fn create_mart(&self, p: &Principal, req: CreateMart) -> AppResult<Mart> {
        let g = self.core.guard("createMart", p).await?;
        let name = Name::parse(&req.name)?;
        let source = TableFullName::parse(&req.source_table)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table_by_name(uow.as_mut(), &source, false).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        let mut mart = Mart {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            name: name.to_string(),
            source_table_id: t.id,
            source_table: t.full_name(),
            snapshot_id: current_snapshot(&t)?,
            served_snapshot_id: None,
            last_job_id: Uuid::nil(),
            created_by: p.name.clone(),
            created_at: self.core.now(),
            refreshed_at: None,
        };
        mart.last_job_id = self.queue_copy(uow.as_mut(), p, &mart, &t).await?;
        uow.marts().insert(&mart).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(mart)
    }

    /// Queue a new copy at the table's snapshot now; the mart keeps serving
    /// the old one until that copy completes (AC-SERVE-02).
    pub async fn refresh_mart(&self, p: &Principal, id: &str) -> AppResult<Mart> {
        let g = self.core.guard("refreshMart", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut mart = load(uow.as_mut(), id).await?;
        let t = uow
            .tables()
            .table_by_id(mart.source_table_id)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Table, &mart.source_table))?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        mart.snapshot_id = current_snapshot(&t)?;
        mart.last_job_id = self.queue_copy(uow.as_mut(), p, &mart, &t).await?;
        uow.marts().update(&mart).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(mart)
    }

    /// Marts of the calling workspace whose source table the caller may SELECT.
    pub async fn list_marts(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<Mart>, Option<String>)> {
        let g = self.core.guard("listMarts", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_MARTS,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.marts().list(cur.after(), n).await?;
            let ids: Vec<_> = batch.iter().map(|m| m.source_table_id).collect();
            let ok = g
                .filter("filter table SELECT", AuthzKind::Table, &ids)
                .await?;
            cur.absorb(batch, ok, n, |m| m.name.clone());
        }
        Ok(cur.finish())
    }

    /// A short-lived token for the query gateway, bound to the caller and the
    /// calling workspace. It names a principal; it grants nothing (P-AUTHZ-03).
    pub async fn create_data_token(
        &self,
        p: &Principal,
        ttl_secs: Option<i64>,
    ) -> AppResult<DataToken> {
        let g = self.core.guard("createDataToken", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let expires_at = data_token_expiry(self.core.now(), ttl_secs)?;
        // resolvePolicies reads the name behind the token's id from here.
        let mut uow = self.core.begin(p.tenant).await?;
        uow.principals().record(p.id(), &p.name).await?;
        let plane = uow.workspaces().by_id(p.tenant.workspace_id).await?;
        uow.commit().await?;
        let urls = self.plane_urls(plane.and_then(|w| w.data_plane_id)).await?;
        // The gateway checks in the caller's own store (ADR-024).
        let account = super::tenancy::load(&self.core, p.tenant.account_id).await?;
        let ai_gateway = account.has_product(crate::domain::Product::Ai);
        let store = account.fga_store.ok_or_else(|| {
            lake_kernel::application::AppError::internal("the account has no authorization store")
        })?;
        let claims = DataTokenClaims::new(p.id(), p.tenant.workspace_id, expires_at.timestamp())
            .in_account(p.tenant.account_id, &store);
        let settings = &self.core.deps.settings;
        Ok(DataToken {
            token: self.core.deps.tokens.sign_data(&claims)?,
            expires_at,
            gateway_url: urls
                .gateway_url
                .unwrap_or_else(|| settings.gateway_url.clone()),
            ai_gateway_url: ai_gateway.then(|| {
                urls.ai_gateway_url
                    .unwrap_or_else(|| settings.ai_gateway_url.clone())
            }),
        })
    }

    /// The gateway URLs of the plane a workspace runs on (None: defaults).
    async fn plane_urls(&self, plane: Option<Uuid>) -> AppResult<PlaneUrls> {
        let Some(id) = plane else {
            return Ok(PlaneUrls::default());
        };
        let plane = self.core.deps.tenancy.planes.get(id).await?;
        Ok(plane.map(|pl| pl.urls).unwrap_or_default())
    }

    async fn queue_copy(
        &self,
        uow: &mut dyn UnitOfWork,
        p: &Principal,
        mart: &Mart,
        t: &Table,
    ) -> AppResult<Uuid> {
        let new = (
            JobKind::ServeCopy,
            copy_payload(mart, t),
            DEFAULT_MAX_ATTEMPTS,
        );
        Ok(enqueue(&self.core, uow, p, new).await?.id)
    }
}

async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Mart> {
    let missing = || AppError::not_found(Missing::Mart, id);
    let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
    uow.marts().get(uuid).await?.ok_or_else(missing)
}
