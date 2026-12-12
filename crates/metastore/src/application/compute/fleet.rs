//! The scheduler's side of compute: the periodic tick that starts, stops
//! and samples computes, and the authentication of attached engines.
//! Neither is an API operation: both run without a caller.

use std::collections::HashMap;

use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{ComputeService, account_profile};
use crate::domain::compute::connection::{parse_credential, secret_matches};
use crate::domain::compute::lifecycle;
use crate::domain::compute::rules::AccountCompute;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{Principal, Tenant};

/// Seconds between health samples of a compute.
const SAMPLE_EVERY_SECS: i64 = 60;
/// An attached compute's last call is recorded at most this often.
const SEEN_EVERY_SECS: i64 = 30;

/// What one tick did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub transitions: usize,
    pub sampled: usize,
}

fn unauthenticated() -> AppError {
    AppError::Unauthenticated("UNAUTHENTICATED: invalid compute credential".into())
}

impl ComputeService {
    /// Move every compute one step (starting to running, idle to stopping,
    /// stopping to stopped, disabled add-ons off) and sample health.
    pub async fn tick(&self) -> AppResult<TickReport> {
        let fleet = self.core.deps.compute.active().await?;
        let now = self.core.now();
        let mut profiles: HashMap<Uuid, AccountCompute> = HashMap::new();
        let mut report = TickReport::default();
        for entry in &fleet {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                profiles.entry(entry.account_id)
            {
                slot.insert(account_profile(&self.core, entry.account_id).await?);
            }
            let enabled = profiles
                .get(&entry.account_id)
                .is_some_and(|p| p.enables(entry.engine));
            if let Some(t) = lifecycle::next(entry, now, enabled)
                && self.core.deps.compute.transition(entry, &t).await?
            {
                report.transitions += 1;
            }
        }
        if self.sample_due(now) {
            self.core.deps.compute.sample(&fleet, now).await?;
            report.sampled = fleet.len();
        }
        Ok(report)
    }

    fn sample_due(&self, now: chrono::DateTime<Utc>) -> bool {
        let Ok(mut last) = self.last_sample.lock() else {
            return false;
        };
        let due = last.is_none_or(|t| now - t >= Duration::seconds(SAMPLE_EVERY_SECS));
        if due {
            *last = Some(now);
        }
        due
    }

    /// The principal of an attached engine's bearer token
    /// (`compute:<client_id>:<secret>`, after the prefix): an external
    /// engine acting in its compute's workspace. Refused while the
    /// compute's engine is not enabled for the account.
    pub async fn authenticate(&self, credential: &str) -> AppResult<Principal> {
        let (client_id, secret) = parse_credential(credential).ok_or_else(unauthenticated)?;
        let found = self.core.deps.compute.credential(client_id).await?;
        let c = found.ok_or_else(unauthenticated)?;
        let stored = c.secret_hash.as_deref().ok_or_else(unauthenticated)?;
        if !secret_matches(secret, stored) {
            return Err(unauthenticated());
        }
        let profile = account_profile(&self.core, c.account_id).await?;
        if !profile.enables(c.engine) {
            return Err(AppError::PermissionDenied(format!(
                "PERMISSION_DENIED: the {} add-on is not enabled for this account.",
                c.engine.as_str()
            )));
        }
        self.mark_seen(c.compute_id).await?;
        let tenant = Tenant {
            account_id: c.account_id,
            workspace_id: c.workspace_id,
        };
        Ok(Principal::new(c.principal, tenant, true))
    }

    /// Record that an attached compute called, at most every 30 seconds
    /// per compute and process.
    async fn mark_seen(&self, compute: Uuid) -> AppResult<()> {
        let now = self.core.now();
        let due = {
            let Ok(mut seen) = self.seen.lock() else {
                return Ok(());
            };
            let due = seen
                .get(&compute)
                .is_none_or(|t| now - *t >= Duration::seconds(SEEN_EVERY_SECS));
            if due {
                seen.insert(compute, now);
            }
            due
        };
        if due {
            self.core.deps.compute.seen(compute, now).await?;
        }
        Ok(())
    }
}
