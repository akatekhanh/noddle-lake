//! Account purge (ADR-039; business-spec platform_operations.lifecycle),
//! replacing the closure stub: once a closing account's export window
//! ends, the periodic pass deletes the account's data and records in every
//! place the platform can reach and leaves a tombstone.
//!
//! The purge is a run of idempotent steps (domain purge::PurgeStep) whose
//! progress is saved after each one in the platform plane, under a lease so
//! two processes never purge one account at once: a failure is recorded
//! and the next pass resumes at the step that failed. A step that waits on
//! a data plane (OLTP drop jobs) returns and is looked at again next pass.
//! The verification counts every purged table again; the report (counts
//! before and after, each step's record, what was left and why) goes to
//! the platform audit log. Usage records and invoices are platform records
//! and are kept.
//!
//! Dev and test fixture accounts (domain purge::is_dev_fixture) can be
//! purged without a closure, only when the platform runs with
//! LAKE_DEV_AUTH=1, never the bootstrap account or a protected name
//! (dev/purge-accounts.sh through lake-purge).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

use super::super::Core;
use super::purge_planes::PlaneJobLink;
use super::purge_steps::{Progress, Steps};
use crate::domain::platform_ops::purge::{PurgeOrigin, PurgeRun, PurgeStep, is_dev_fixture};
use crate::domain::platform_ops::staff::StaffAction;
use crate::ports::StaffRecords;
use crate::ports::purge::{
    AuthzPurge, DataPlanePurge, OltpDrops, PurgeAccount, PurgeInstance, PurgeJournal, StoragePurge,
    TenantRecords,
};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Tenant;
use lake_kernel::ports::{Clock, IdGenerator};

/// How long one pass holds an account's purge lease.
const LEASE_SECS: i64 = 600;

/// The purge's adapters (absent in a process without a lake_purger login).
#[derive(Clone)]
pub struct PurgePorts {
    pub records: Arc<dyn TenantRecords>,
    pub journal: Arc<dyn PurgeJournal>,
    pub authz: Arc<dyn AuthzPurge>,
    /// Managed storage through this process's own identity (saas); None in
    /// a process that holds none.
    pub storage: Option<Arc<dyn StoragePurge>>,
    /// The workspace purges; the metastore process replaces what the
    /// wiring sets with workspace_purge jobs (`PurgeService::of_core`).
    pub workspaces: Arc<dyn DataPlanePurge>,
}

/// Settings the purge needs (no secrets).
#[derive(Clone, Debug)]
pub struct PurgeSettings {
    /// The managed bucket.
    pub bucket: String,
    /// The deployment's bootstrap account: never purged.
    pub bootstrap_account: Uuid,
    /// LAKE_DEV_AUTH=1: fixture accounts may be purged without a closure.
    pub dev_auth: bool,
    /// Days an OLTP drop may stay unfinished before its database is
    /// reported as left to the customer (an unreachable data plane).
    pub data_plane_wait_days: i64,
}

/// Everything the purge depends on.
pub struct PurgeDeps {
    pub ports: PurgePorts,
    /// Closures and the platform audit log.
    pub staff: Arc<dyn StaffRecords>,
    /// None where the jobs cannot be queued (lake-purge): an account with
    /// database instances is then refused.
    pub oltp: Option<Arc<dyn OltpDrops>>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub settings: PurgeSettings,
}

/// Runs account purges.
#[derive(Clone)]
pub struct PurgeService {
    deps: Arc<PurgeDeps>,
}

/// OLTP drops queued through this process's own services.
struct CoreOltpDrops(Arc<Core>);

#[async_trait]
impl OltpDrops for CoreOltpDrops {
    async fn queue_drop(&self, account: Uuid, instance: &PurgeInstance) -> AppResult<Uuid> {
        let tenant = Tenant {
            account_id: account,
            workspace_id: instance.workspace_id,
        };
        super::super::oltp::queue_purge_drop(&self.0, tenant, instance.id).await
    }
}

impl PurgeService {
    pub fn new(deps: PurgeDeps) -> Self {
        PurgeService {
            deps: Arc::new(deps),
        }
    }

    /// The purge of the metastore process, when it has a lake_purger login.
    /// Workspace purges become workspace_purge jobs on the data planes,
    /// queued through this process (`purge_planes`).
    pub(super) fn of_core(core: &Arc<Core>) -> Option<Self> {
        let mut ports = core.deps.platform.purge.clone()?;
        let wait_days = 7;
        ports.workspaces = Arc::new(PlaneJobLink::new(core.clone(), Duration::days(wait_days)));
        let settings = &core.deps.settings;
        Some(PurgeService::new(PurgeDeps {
            ports,
            staff: core.deps.platform.staff.clone(),
            oltp: Some(Arc::new(CoreOltpDrops(core.clone()))),
            clock: core.deps.clock.clone(),
            ids: core.deps.ids.clone(),
            settings: PurgeSettings {
                bucket: settings.bucket.clone(),
                bootstrap_account: settings.tenancy.bootstrap.account_id,
                dev_auth: false,
                data_plane_wait_days: wait_days,
            },
        }))
    }

    async fn account(&self, id: Uuid) -> AppResult<PurgeAccount> {
        self.deps
            .ports
            .records
            .account(id)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Account, id))
    }

    /// The periodic pass: purge every account whose closure is past its
    /// export window; a verified one becomes deleted. Returns how many
    /// were completed; a failing account is logged and retried next pass.
    pub async fn run_due(&self) -> AppResult<usize> {
        let now = self.deps.clock.now();
        let mut done = 0;
        for mut closure in self.deps.staff.open_closures().await? {
            if !closure.due(now) {
                continue;
            }
            let id = closure.account_id;
            let run = match self.purge(id, PurgeOrigin::Closure).await {
                Ok(run) => run,
                Err(e) => {
                    tracing::warn!(account = %id, error = %e, "account purge failed; retried next pass");
                    continue;
                }
            };
            if run.step == PurgeStep::Done {
                closure.mark_purged(self.deps.clock.now())?;
                self.deps.staff.save_closure(&closure).await?;
                done += 1;
            }
        }
        Ok(done)
    }

    /// Purge a dev or test fixture account without a closure (LAKE_DEV_AUTH=1).
    pub async fn purge_fixture(&self, id: Uuid) -> AppResult<PurgeRun> {
        let account = self.account(id).await?;
        if !self.deps.settings.dev_auth {
            return Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: fixture accounts are purged only with LAKE_DEV_AUTH=1".into(),
            ));
        }
        if !is_dev_fixture(&account.name) {
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: {} is not a dev fixture account",
                account.name
            )));
        }
        self.purge(id, PurgeOrigin::DevFixture).await
    }

    /// The recorded run of an account, if any.
    pub async fn run(&self, id: Uuid) -> AppResult<Option<PurgeRun>> {
        self.deps.ports.journal.run(id).await
    }

    /// Start or resume the purge of `id` under the lease.
    async fn purge(&self, id: Uuid, origin: PurgeOrigin) -> AppResult<PurgeRun> {
        if id == self.deps.settings.bootstrap_account {
            return Err(AppError::FailedPrecondition(
                "FAILED_PRECONDITION: the bootstrap account is never purged".into(),
            ));
        }
        let journal = &self.deps.ports.journal;
        match journal.run(id).await? {
            Some(run) if run.step == PurgeStep::Done => return Ok(run),
            Some(_) => {}
            None => {
                let a = self.account(id).await?;
                let run = PurgeRun::start((a.id, &a.name, &a.mode), origin, self.deps.clock.now());
                journal.save(&run).await?;
            }
        }
        let holder = self.deps.ids.new_id();
        if !self.claim(id, holder).await? {
            return Err(AppError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: account {id} is being purged by another process"
            )));
        }
        // Read again under the lease: another process may have moved it on.
        let mut run = journal
            .run(id)
            .await?
            .ok_or_else(|| AppError::internal(format!("the purge run of {id} vanished")))?;
        let result = self.steps(&mut run, holder).await;
        if let Err(e) = &result {
            run.fail(e.to_string(), self.deps.clock.now());
        }
        journal.save(&run).await?;
        journal.release(id, holder).await?;
        result.map(|()| run)
    }

    async fn claim(&self, id: Uuid, holder: Uuid) -> AppResult<bool> {
        let until = self.deps.clock.now() + Duration::seconds(LEASE_SECS);
        self.deps.ports.journal.claim(id, holder, until).await
    }

    /// Run steps until done or one waits, saving after each.
    async fn steps(&self, run: &mut PurgeRun, holder: Uuid) -> AppResult<()> {
        let account = self.account(run.account_id).await?;
        let steps = Steps::new(&self.deps, &account);
        while run.step != PurgeStep::Done {
            if steps.step(run).await? == Progress::Wait {
                return Ok(());
            }
            if run.step == PurgeStep::Verify {
                self.report(run, &account).await?;
            }
            run.advance(self.deps.clock.now());
            self.deps.ports.journal.save(run).await?;
            if !self.claim(run.account_id, holder).await? {
                return Err(AppError::FailedPrecondition(
                    "FAILED_PRECONDITION: the purge lease was lost".into(),
                ));
            }
        }
        Ok(())
    }

    /// The verification report in the platform audit log.
    async fn report(&self, run: &PurgeRun, account: &PurgeAccount) -> AppResult<()> {
        let entry = StaffAction {
            id: self.deps.ids.new_id(),
            at: self.deps.clock.now(),
            actor: "system".into(),
            roles: Vec::new(),
            action: "purgeAccount".into(),
            account_id: Some(run.account_id),
            target: None,
            before: Some(json!({
                "name": account.name,
                "mode": account.mode,
                "status": account.status,
                "origin": run.origin.as_str(),
                "started_at": run.started_at,
            })),
            after: Some(json!({ "status": "deleted", "report": run.report })),
        };
        self.deps.staff.record_action(&entry).await
    }
}
