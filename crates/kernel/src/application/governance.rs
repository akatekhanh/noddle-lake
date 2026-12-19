//! What every context's services share to authorize and to commit: the
//! authorizer, the outbox relay and the recent tuple changes, so a change
//! made by any context makes the later checks it can reach read fresh
//! (application::freshness).

use std::sync::Arc;

use chrono::Duration;

use super::AppResult;
use super::authz::{Declaration, Guard};
use super::freshness::Freshness;
use crate::domain::{Principal, Tenant};
use crate::ports::{Authorizer, Clock, OutboxRelay, UnitOfWork};

/// Guards and commits for every context.
pub struct Governance {
    authorizer: Arc<dyn Authorizer>,
    relay: Arc<dyn OutboxRelay>,
    freshness: Freshness,
}

impl Governance {
    /// Checks a commit's tuples reach read fresh for `fresh_window_secs`.
    pub fn new(
        authorizer: Arc<dyn Authorizer>,
        relay: Arc<dyn OutboxRelay>,
        clock: Arc<dyn Clock>,
        fresh_window_secs: i64,
    ) -> Self {
        let freshness = Freshness::new(clock, Duration::seconds(fresh_window_secs));
        Governance {
            authorizer,
            relay,
            freshness,
        }
    }

    /// The authorizer, for questions that are not checks (has_relation, explain).
    pub fn authorizer(&self) -> &dyn Authorizer {
        self.authorizer.as_ref()
    }

    /// The guard of one operation, after the workspace gate (AC-WS-01).
    pub async fn guard<'a>(
        &'a self,
        declaration: Declaration,
        principal: &'a Principal,
    ) -> AppResult<Guard<'a>> {
        let plan = self.freshness.plan(principal.tenant.account_id);
        let guard = Guard::new(self.authorizer.as_ref(), plan, declaration, principal);
        guard.gate().await?;
        Ok(guard)
    }

    /// Commit rows and outbox together, then apply the tuples before the
    /// caller gets an answer (data_paths.grant_change).
    pub async fn commit(&self, uow: Box<dyn UnitOfWork>, tenant: Tenant) -> AppResult<()> {
        uow.commit().await?;
        let applied = self.relay.flush(tenant.account_id).await?;
        self.freshness.record(tenant.account_id, &applied);
        Ok(())
    }
}
