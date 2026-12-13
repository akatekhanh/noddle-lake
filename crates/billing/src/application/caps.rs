//! Budget hard caps at compute start (domain::caps): the port the
//! metastore's compute and warehouse start paths call before a stopped
//! managed compute moves to starting. It reads only the account's budgets
//! (at most MAX_BUDGETS, each carrying the cycle its cap was reached in),
//! so a start pays one indexed read.

use std::sync::Arc;

use uuid::Uuid;

use crate::domain::caps::{ComputeStart, refusal, refusing_cap};
use crate::domain::invoices::cycle_of;
use crate::ports::BudgetStore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::Clock;

#[derive(Clone)]
pub struct HardCaps {
    budgets: Arc<dyn BudgetStore>,
    clock: Arc<dyn Clock>,
}

impl HardCaps {
    pub fn new(budgets: Arc<dyn BudgetStore>, clock: Arc<dyn Clock>) -> Self {
        HardCaps { budgets, clock }
    }

    /// RESOURCE_EXHAUSTED naming the budget when a reached hard cap covers
    /// this start; a workspace's default compute is never refused.
    pub async fn admit_start(&self, account: Uuid, start: &ComputeStart<'_>) -> AppResult<()> {
        if start.default_compute {
            return Ok(());
        }
        let budgets = self.budgets.budgets(Some(account)).await?;
        let cycle = cycle_of(self.clock.now()).0;
        match refusing_cap(&budgets, start, cycle) {
            Some(b) => Err(AppError::ResourceExhausted(refusal(b))),
            None => Ok(()),
        }
    }
}
