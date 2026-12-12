//! The steps of an account purge (purge.rs drives them). Each is
//! idempotent and records what it did in the run's report, so a repeated
//! step after a failure does no harm.

use chrono::Duration;

use super::purge::PurgeDeps;
use crate::domain::platform_ops::purge::{PurgeRun, PurgeStep, managed_prefixes};
use crate::domain::platform_ops::purge_plan::{PurgePlan, leftovers, plan};
use crate::ports::purge::{Holdings, PlaneReach, PurgeAccount, WorkspacePurge};
use lake_kernel::application::{AppError, AppResult};

/// Whether a step finished or waits for a data plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Done,
    Wait,
}

/// The steps of one account's purge.
pub struct Steps<'a> {
    deps: &'a PurgeDeps,
    account: &'a PurgeAccount,
}

fn precondition(msg: String) -> AppError {
    AppError::FailedPrecondition(format!("FAILED_PRECONDITION: {msg}"))
}

/// `ws_<id without dashes>`: the workspace's serving database.
fn serving_database(workspace: uuid::Uuid) -> String {
    format!("ws_{}", workspace.simple())
}

impl<'a> Steps<'a> {
    pub fn new(deps: &'a PurgeDeps, account: &'a PurgeAccount) -> Self {
        Steps { deps, account }
    }

    /// Run the run's current step.
    pub async fn step(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        match run.step {
            PurgeStep::Freeze => self.freeze(run).await,
            PurgeStep::DataPlane => self.data_plane(run).await,
            PurgeStep::Authz => self.authz(run).await,
            PurgeStep::Records => self.records(run).await,
            PurgeStep::Verify => self.verify(run).await,
            PurgeStep::Done => Ok(Progress::Done),
        }
    }

    /// The plan from the live catalog; a table the purge cannot reach
    /// stops it before anything is deleted.
    async fn plan(&self) -> AppResult<PurgePlan> {
        let (tables, keys) = self.deps.ports.records.schema().await?;
        plan(&tables, &keys).map_err(|e| precondition(e.to_string()))
    }

    async fn holdings(&self) -> AppResult<Holdings> {
        self.deps.ports.records.holdings(self.account.id).await
    }

    /// Counts before, then read-only and credentials gone.
    async fn freeze(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        let records = &self.deps.ports.records;
        let id = self.account.id;
        let plan = self.plan().await?;
        let holdings = self.holdings().await?;
        if !holdings.instances.is_empty() && self.deps.oltp.is_none() {
            return Err(precondition(format!(
                "account {} has {} database instance(s) and this process cannot queue their drops: \
                 delete them with deleteDatabaseInstance first, or let the metastore's periodic pass purge it",
                self.account.name,
                holdings.instances.len()
            )));
        }
        run.report.workspaces = holdings.workspaces;
        run.report.before = records.counts(id, &plan.order).await?;
        run.report.retained = records.counts(id, &plan.retained).await?;
        records.freeze(id).await?;
        Ok(Progress::Done)
    }

    /// Secrets, managed storage, serving databases, then OLTP databases
    /// (the only part that waits).
    async fn data_plane(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        let holdings = self.holdings().await?;
        if run.report.data_plane.shred_tombstone.is_none() {
            let seq = self
                .deps
                .ports
                .records
                .shred_tombstone(self.account.id)
                .await?;
            run.report.data_plane.shred_tombstone = Some(seq);
        }
        if !run.report.data_plane.storage_done {
            self.storage(run, &holdings).await?;
        }
        if !run.report.data_plane.serving_done {
            if self.serving(run, &holdings).await? == Progress::Wait {
                return Ok(Progress::Wait);
            }
            run.report.data_plane.serving_done = true;
        }
        self.oltp(run, &holdings).await
    }

    /// Managed prefixes: deleted here in saas; in hybrid by the
    /// customer's agent (the workspace purge); in byoc with the deployment.
    async fn storage(&self, run: &mut PurgeRun, holdings: &Holdings) -> AppResult<()> {
        let bucket = &self.deps.settings.bucket;
        let id = self.account.id;
        let mut candidates = holdings.storage.clone();
        candidates.push(format!("s3://{bucket}/accounts/{id}/"));
        for ws in &holdings.workspaces {
            candidates.push(format!("s3://{bucket}/oltp-backups/{ws}/"));
        }
        let choice = managed_prefixes(
            bucket,
            (id, &holdings.workspaces),
            &candidates,
            &holdings.external,
        );
        let report = &mut run.report.data_plane;
        for (prefix, reason) in choice.left {
            report.storage.left.push(format!("{prefix} ({reason})"));
        }
        match (self.account.mode.as_str(), &self.deps.ports.storage) {
            ("saas", Some(storage)) => {
                for prefix in &choice.delete {
                    report.storage.objects_removed += storage.delete_prefix(prefix).await?;
                }
                report.storage.prefixes = choice.delete;
            }
            ("hybrid", _) => report.storage.prefixes = choice.delete,
            (mode, _) => {
                let why = match mode {
                    "byoc" => "byoc: removed when the deployment is decommissioned (runbook)",
                    _ => "this process holds no storage identity",
                };
                for prefix in choice.delete {
                    report.storage.left.push(format!("{prefix} ({why})"));
                }
            }
        }
        report.storage_done = true;
        Ok(())
    }

    /// Each workspace's serving database (and, in hybrid, the managed
    /// prefixes with the first workspace) through the workspace purge.
    async fn serving(&self, run: &mut PurgeRun, holdings: &Holdings) -> AppResult<Progress> {
        let hybrid = self.account.mode == "hybrid";
        let dp = &mut run.report.data_plane;
        let (mut left, mut storage_left) = (Vec::new(), Vec::new());
        let mut waiting = false;
        for (n, ws) in holdings.workspaces.iter().enumerate() {
            let storage_prefixes = match (hybrid, n) {
                (true, 0) => dp.storage.prefixes.clone(),
                _ => Vec::new(),
            };
            let request = WorkspacePurge {
                account_id: self.account.id,
                workspace_id: *ws,
                storage_prefixes,
                serving: true,
            };
            match self.deps.ports.workspaces.purge_workspace(&request).await? {
                PlaneReach::Done => {}
                PlaneReach::Pending => waiting = true,
                PlaneReach::Unavailable(why) => {
                    let db = serving_database(*ws);
                    left.push(format!("serving: {db}, {db}_ro ({why})"));
                    for prefix in &request.storage_prefixes {
                        storage_left.push(format!("{prefix} ({why})"));
                    }
                }
            }
        }
        if waiting {
            return Ok(Progress::Wait);
        }
        dp.left.extend(left);
        dp.storage.left.extend(storage_left);
        Ok(Progress::Done)
    }

    /// Queue each instance's drop once, then wait for the jobs; a data
    /// plane that does not run them within the wait is reported.
    async fn oltp(&self, run: &mut PurgeRun, holdings: &Holdings) -> AppResult<Progress> {
        let now = self.deps.clock.now();
        let dp = &mut run.report.data_plane;
        if dp.oltp_queued_at.is_none() && !holdings.instances.is_empty() {
            let drops =
                self.deps.oltp.as_ref().ok_or_else(|| {
                    precondition("this process cannot queue database drops".into())
                })?;
            for instance in &holdings.instances {
                dp.oltp_jobs
                    .push(drops.queue_drop(self.account.id, instance).await?);
                dp.oltp_databases.push(instance.database.clone());
            }
            dp.oltp_queued_at = Some(now);
        }
        if dp.oltp_jobs.is_empty() {
            return Ok(Progress::Done);
        }
        let states = self
            .deps
            .ports
            .records
            .job_states(self.account.id, &dp.oltp_jobs)
            .await?;
        let open: Vec<_> = states
            .iter()
            .filter(|(_, s)| s == "pending" || s == "running")
            .collect();
        let waited = dp.oltp_queued_at.map_or(Duration::zero(), |at| now - at);
        if !open.is_empty() && waited < Duration::days(self.deps.settings.data_plane_wait_days) {
            return Ok(Progress::Wait);
        }
        for (job, status) in &states {
            if status != "succeeded" {
                dp.left.push(format!(
                    "oltp: drop job {job} is {status} (data plane unreachable or failing): its database and logins are left"
                ));
            }
        }
        Ok(Progress::Done)
    }

    /// The account's own store, or only its tuples in a shared one.
    async fn authz(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        let Some(store) = self.account.fga_store.clone() else {
            return Ok(Progress::Done);
        };
        let ports = &self.deps.ports;
        let users = ports.records.store_users(&store, self.account.id).await?;
        let bootstrap = ports.authz.bootstrap_store().await?;
        let report = &mut run.report.authz;
        report.store = Some(store.clone());
        report.shared = users > 0 || bootstrap.as_deref() == Some(store.as_str());
        if report.shared {
            let mut ids = ports.records.object_ids(self.account.id).await?;
            ids.insert(self.account.id);
            report.tuples_deleted = ports.authz.delete_tuples_of(&store, &ids).await?;
        } else {
            report.tuples_deleted = ports.authz.delete_store(&store).await?;
            report.store_deleted = true;
        }
        Ok(Progress::Done)
    }

    async fn records(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        let plan = self.plan().await?;
        run.report.detached = plan
            .detach
            .iter()
            .map(|d| format!("{}({})", d.table, d.columns.join(", ")))
            .collect();
        run.report.deleted = self
            .deps
            .ports
            .records
            .delete(self.account.id, &plan)
            .await?;
        Ok(Progress::Done)
    }

    /// Every purged table is empty for the account; then the tombstone.
    /// Rows left send the run back to the records step.
    async fn verify(&self, run: &mut PurgeRun) -> AppResult<Progress> {
        let records = &self.deps.ports.records;
        let plan = self.plan().await?;
        run.report.after = records.counts(self.account.id, &plan.order).await?;
        run.report.retained = records.counts(self.account.id, &plan.retained).await?;
        let left = leftovers(&run.report.after);
        if !left.is_empty() {
            run.step = PurgeStep::Records;
            return Err(AppError::Internal(anyhow::anyhow!(
                "purge verification found rows left: {left:?}"
            )));
        }
        records.tombstone(self.account.id).await?;
        Ok(Progress::Done)
    }
}
