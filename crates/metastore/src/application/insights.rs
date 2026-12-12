//! Query history (business-spec insights.query_history, openapi
//! listQueryHistory): the M1 entries the query gateway reports.
//!
//! Visibility: any workspace member may list; they see their own statements,
//! and everyone's on the computes where they hold CAN_MONITOR. That per-row
//! rule is asked of OpenFGA only for computes that appear in other
//! principals' rows, once per compute and page.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use crate::domain::insights::{
    HistoryFilter, HistoryKey, MAX_REPORT, PAGE_SIZE, QueryHistoryEntry, decode_key, encode_key,
};
use lake_kernel::application::{AppError, AppResult, Guard};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

/// Batches read per page before a short page is returned with a token.
const SCAN_BATCHES: usize = 10;

#[derive(Clone)]
pub struct InsightsService {
    core: Arc<Core>,
}

/// One page of history.
pub type HistoryPage = (Vec<QueryHistoryEntry>, Option<String>);

impl InsightsService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        InsightsService { core }
    }

    /// The computes among `ids` the caller may monitor (the declared
    /// `filter compute CAN_MONITOR`).
    async fn monitored(g: &Guard<'_>, ids: &[Uuid]) -> AppResult<BTreeSet<Uuid>> {
        let held = g
            .filter("filter compute CAN_MONITOR", AuthzKind::Compute, ids)
            .await?;
        Ok(ids
            .iter()
            .zip(held)
            .filter(|(_, h)| *h)
            .map(|(id, _)| *id)
            .collect())
    }

    /// Entries of `batch` the caller may see; `decided` caches each compute.
    async fn visible(
        g: &Guard<'_>,
        p: &Principal,
        batch: Vec<QueryHistoryEntry>,
        decided: &mut BTreeMap<Uuid, bool>,
    ) -> AppResult<Vec<QueryHistoryEntry>> {
        let ask: BTreeSet<Uuid> = batch
            .iter()
            .filter(|e| e.principal != p.name && !decided.contains_key(&e.compute_id))
            .map(|e| e.compute_id)
            .collect();
        let ask: Vec<Uuid> = ask.into_iter().collect();
        let allowed = Self::monitored(g, &ask).await?;
        for id in ask {
            decided.insert(id, allowed.contains(&id));
        }
        let monitored: BTreeSet<Uuid> = decided
            .iter()
            .filter(|(_, v)| **v)
            .map(|(k, _)| *k)
            .collect();
        Ok(batch
            .into_iter()
            .filter(|e| e.visible_to(&p.name, &monitored))
            .collect())
    }

    /// listQueryHistory: newest first, PAGE_SIZE per page.
    pub async fn list_query_history(
        &self,
        p: &Principal,
        filter: HistoryFilter,
        page_token: Option<&str>,
    ) -> AppResult<HistoryPage> {
        let g = self.core.guard("listQueryHistory", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        filter.validate()?;
        let mut after: Option<HistoryKey> = match page_token.filter(|t| !t.is_empty()) {
            Some(t) => Some(decode_key(t)?),
            None => None,
        };
        let mut uow = self.core.begin(p.tenant).await?;
        let (mut out, mut decided) = (Vec::new(), BTreeMap::new());
        for _ in 0..SCAN_BATCHES {
            let batch = uow.query_history().list(&filter, after, PAGE_SIZE).await?;
            let full = batch.len() == PAGE_SIZE;
            for e in Self::visible(&g, p, batch.clone(), &mut decided).await? {
                if out.len() < PAGE_SIZE {
                    after = Some((e.started_at, e.statement_id));
                    out.push(e);
                }
            }
            if out.len() >= PAGE_SIZE || !full {
                let more = full || out.len() >= PAGE_SIZE;
                return Ok((out, more.then(|| after.map(encode_key)).flatten()));
            }
            after = batch.last().map(|e| (e.started_at, e.statement_id));
        }
        Ok((out, after.map(encode_key)))
    }

    /// The query gateway's report (gateway channel): upsert entries per
    /// workspace. `account` is the bootstrap account for entries without one.
    pub async fn record(&self, entries: Vec<(Uuid, QueryHistoryEntry)>) -> AppResult<usize> {
        if entries.len() > MAX_REPORT {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: at most {MAX_REPORT} entries per report"
            )));
        }
        let mut by_tenant: BTreeMap<(Uuid, Uuid), Vec<QueryHistoryEntry>> = BTreeMap::new();
        for (account, e) in entries {
            e.validate()?;
            by_tenant
                .entry((account, e.workspace_id))
                .or_default()
                .push(e);
        }
        let mut written = 0;
        for ((account_id, workspace_id), rows) in by_tenant {
            let tenant = Tenant {
                account_id,
                workspace_id,
            };
            let mut uow = self.core.begin(tenant).await?;
            uow.query_history().upsert(&rows).await?;
            self.core.commit(uow, tenant).await?;
            written += rows.len();
        }
        Ok(written)
    }
}
