//! Budget hard caps at compute start (business-spec
//! platform_operations.billing; the decision is lake_billing's
//! `caps::HardCaps`). Every path that moves a stopped managed compute or SQL
//! warehouse to starting - startCompute, a queued job's auto-start and a
//! statement's warehouse auto-start - calls `admit_start` first; running
//! computes, each workspace's default compute and attached engines are
//! never refused.

use std::collections::BTreeMap;
use std::sync::Arc;

use uuid::Uuid;

use super::super::Core;
use crate::domain::compute::{Compute, RunMode};
use lake_billing::application::caps::HardCaps;
use lake_billing::domain::caps::ComputeStart;
use lake_billing::ports::BudgetStore;
use lake_kernel::application::AppResult;

/// RESOURCE_EXHAUSTED naming the budget when a reached hard cap of the
/// account covers starting `c`. Computes carry no custom tags yet, so only
/// account and workspace budgets can cover one today.
pub(crate) async fn admit_start(core: &Core, account: Uuid, c: &Compute) -> AppResult<()> {
    if c.run_mode != RunMode::Managed || c.is_default {
        return Ok(());
    }
    let budgets: Arc<dyn BudgetStore> = core.deps.platform.billing.store.clone();
    let caps = HardCaps::new(budgets, core.deps.clock.clone());
    let tags = BTreeMap::new();
    let start = ComputeStart {
        workspace_id: c.workspace_id,
        tags: &tags,
        default_compute: c.is_default,
    };
    caps.admit_start(account, &start).await
}
