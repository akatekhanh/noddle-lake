//! Daily use of database instances (business-spec oltp, phase 8):
//! setDatabaseInstanceState, listDatabaseBackups, createDatabaseBackup and
//! the scheduler's daily backups.
//!
//! A stop or start queues one job and records STOPPING or STARTING in the
//! same unit of work; the job's success makes it STOPPED or AVAILABLE. A
//! backup is a job too: the data plane dumps the database into its own
//! storage under the workspace's prefix; the control plane keeps the job,
//! the kind and the expiry. Capacity and retention are settings the data
//! plane applies (connection limits at the next login, expiry here).

use chrono::Duration;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{OltpService, instance_by_name, queue};
use crate::application::Core;
use crate::application::scheduler::JobSpec;
use crate::domain::oltp_daily::{
    BACKUP_EVERY_HOURS, BackupKind, DatabaseBackup, ExpiredStep, OltpAction, Target,
    check_capacity, check_retention, expired_step, expiry, transition,
};
use crate::domain::{DatabaseInstance, InstanceState, JobKind, JobStatus};
use crate::ports::{ExpiredBackup, UnitOfWork};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// Backups listed per instance.
pub const MAX_BACKUPS: usize = 100;
/// Instances the scheduler backs up per pass.
const BACKUPS_PER_PASS: usize = 50;
/// Expired backups the scheduler handles per pass.
const EXPIRED_PER_PASS: usize = 100;

/// setDatabaseInstanceState's body.
#[derive(Clone, Debug, Default)]
pub struct SetInstanceState {
    pub state: String,
    pub capacity: Option<String>,
    pub backup_retention_days: Option<i32>,
}

impl JobSpec {
    /// agent.proto JobSpec.kind: a daily-use oltp_provision job goes out as
    /// `oltp_state` or `oltp_backup`, every other job as its kind.
    pub fn wire_kind(&self) -> &'static str {
        match self.oltp_provision.as_ref().and_then(|p| p.action) {
            Some(action) => action.wire_kind(),
            None => self.kind.as_str(),
        }
    }
}

fn action_payload(i: &DatabaseInstance, action: OltpAction) -> Value {
    json!({
        "instance_id": i.id.to_string(),
        "database": i.database(),
        "action": action.as_str(),
    })
}

/// The state a stop or start left behind when its job failed: try again
/// from where it started.
async fn settled(uow: &mut dyn UnitOfWork, i: &DatabaseInstance) -> AppResult<InstanceState> {
    if !matches!(i.state, InstanceState::Stopping | InstanceState::Starting) {
        return Ok(i.state);
    }
    let failed = uow
        .jobs()
        .get(i.last_job_id)
        .await?
        .is_some_and(|j| matches!(j.status, JobStatus::Failed | JobStatus::Cancelled));
    Ok(match (failed, i.state) {
        (true, InstanceState::Stopping) => InstanceState::Available,
        (true, InstanceState::Starting) => InstanceState::Stopped,
        _ => i.state,
    })
}

/// Queue a backup of `i` owned and run by `p`, and record it.
async fn backup(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    i: &DatabaseInstance,
    kind: BackupKind,
) -> AppResult<DatabaseBackup> {
    if i.state != InstanceState::Available {
        return Err(AppError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: database instance {} is {}; only an available instance is backed up",
            i.name,
            i.state.as_str()
        )));
    }
    let payload = action_payload(i, OltpAction::Backup);
    let id = queue(core, uow, p, &p.name, (JobKind::OltpProvision, payload)).await?;
    let now = core.now();
    let b = DatabaseBackup {
        id,
        workspace_id: i.workspace_id,
        instance_id: i.id,
        kind,
        created_at: now,
        expires_at: expiry(kind, now, i.backup_retention_days),
        job_status: JobStatus::Pending,
        size_bytes: None,
    };
    uow.oltp_daily().insert_backup(&b).await?;
    Ok(b)
}

impl OltpService {
    /// setDatabaseInstanceState: stop or start, and change capacity or retention.
    pub async fn set_state(
        &self,
        p: &Principal,
        name: &str,
        req: SetInstanceState,
    ) -> AppResult<DatabaseInstance> {
        let g = self.core.guard("setDatabaseInstanceState", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut i = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            i.id,
        )
        .await?;
        let target = Target::parse(&req.state)?;
        if let Some(c) = &req.capacity {
            check_capacity(c)?;
            i.capacity = c.clone();
        }
        if let Some(days) = req.backup_retention_days {
            check_retention(days)?;
            i.backup_retention_days = days;
        }
        let current = settled(uow.as_mut(), &i).await?;
        let change =
            transition(current, target).map_err(|e| AppError::FailedPrecondition(e.to_string()))?;
        if let Some((action, state)) = change {
            let payload = action_payload(&i, action);
            i.last_job_id = queue(
                &self.core,
                uow.as_mut(),
                p,
                &p.name,
                (JobKind::OltpProvision, payload),
            )
            .await?;
            i.state = state;
        }
        uow.oltp_daily().save_instance(&i).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(i)
    }

    /// listDatabaseBackups: unexpired backups, newest first.
    pub async fn list_backups(&self, p: &Principal, name: &str) -> AppResult<Vec<DatabaseBackup>> {
        let g = self.core.guard("listDatabaseBackups", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let i = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            i.id,
        )
        .await?;
        uow.oltp_daily()
            .list_backups(i.id, self.core.now(), MAX_BACKUPS)
            .await
    }

    /// createDatabaseBackup: a manual backup, kept until the instance goes.
    pub async fn create_backup(&self, p: &Principal, name: &str) -> AppResult<DatabaseBackup> {
        let g = self.core.guard("createDatabaseBackup", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let i = instance_by_name(uow.as_mut(), name).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            i.id,
        )
        .await?;
        let b = backup(&self.core, uow.as_mut(), p, &i, BackupKind::Manual).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(b)
    }

    /// The scheduler's pass: back up every available instance whose last
    /// scheduled backup is a day old, as its owner. Returns how many were
    /// queued; an instance that fails is retried on the next pass.
    pub async fn schedule_backups(&self) -> AppResult<usize> {
        let before = self.core.now() - Duration::hours(BACKUP_EVERY_HOURS);
        let due = self
            .core
            .deps
            .oltp_fleet
            .due_backups(before, BACKUPS_PER_PASS)
            .await?;
        let mut queued = 0;
        for d in due {
            if self.scheduled_backup(d.tenant, d.instance_id).await.is_ok() {
                queued += 1;
            }
        }
        Ok(queued)
    }

    async fn scheduled_backup(
        &self,
        tenant: lake_kernel::domain::Tenant,
        id: Uuid,
    ) -> AppResult<()> {
        let mut uow = self.core.begin(tenant).await?;
        let Some(i) = uow.oltp().instance(id).await? else {
            return Ok(());
        };
        let owner = Principal::new(i.owner.clone(), tenant, false);
        backup(&self.core, uow.as_mut(), &owner, &i, BackupKind::Scheduled).await?;
        self.core.commit(uow, tenant).await
    }
}

impl OltpService {
    /// The scheduler's expiry pass (backup_retention_days): an expired
    /// backup whose jobs have settled gets a job that deletes its dump from
    /// the data plane's backup storage, as the instance's owner; once that
    /// job succeeded, the backup's record goes too. Returns how many
    /// deletion jobs were queued and records dropped; a backup that fails
    /// is tried again on the next pass.
    pub async fn expire_backups(&self) -> AppResult<(usize, usize)> {
        let now = self.core.now();
        let expired = self
            .core
            .deps
            .oltp_fleet
            .expired_backups(now, EXPIRED_PER_PASS)
            .await?;
        let (mut queued, mut forgotten) = (0, 0);
        for e in expired {
            match expired_step(e.backup_status, e.deletion_status) {
                ExpiredStep::Wait => {}
                ExpiredStep::Forget => {
                    if self.forget(&e).await.is_ok() {
                        forgotten += 1;
                    }
                }
                ExpiredStep::Delete => {
                    if self.queue_deletion(&e).await.is_ok() {
                        queued += 1;
                    }
                }
            }
        }
        Ok((queued, forgotten))
    }

    async fn forget(&self, e: &ExpiredBackup) -> AppResult<()> {
        let mut uow = self.core.begin(e.tenant).await?;
        uow.oltp_daily().forget_backup(e.backup_id).await?;
        self.core.commit(uow, e.tenant).await
    }

    async fn queue_deletion(&self, e: &ExpiredBackup) -> AppResult<()> {
        let mut uow = self.core.begin(e.tenant).await?;
        let Some(i) = uow.oltp().instance(e.instance_id).await? else {
            return Ok(());
        };
        let owner = Principal::new(i.owner.clone(), e.tenant, false);
        let mut payload = action_payload(&i, OltpAction::DeleteBackup);
        payload["backup_id"] = json!(e.backup_id.to_string());
        let job = queue(
            &self.core,
            uow.as_mut(),
            &owner,
            &owner.name,
            (JobKind::OltpProvision, payload),
        )
        .await?;
        uow.oltp_daily()
            .set_backup_deletion(e.backup_id, job)
            .await?;
        self.core.commit(uow, e.tenant).await
    }
}
