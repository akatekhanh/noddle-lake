//! Daily use of a database instance (phase 8): stop or start its database
//! (`oltp_state`), dump it into backup storage (`oltp_backup`) or, with
//! drop set, delete an expired backup's dump (`oltp_backup`). The backup
//! travels as agent.proto OltpProvision.backup_id (its dump job's id). All
//! are claimed through an oltp_provision offer; the control plane receives
//! only a size.

use std::path::Path;

use lake_oltp::domain::check_ident;
use lake_oltp::ports::DatabaseAdmin;
use serde_json::{Value, json};

use super::executor::{StepFailure, fatal, transient};
use crate::domain::job::{ClaimedJob, JobKind, OltpProvision};
use crate::domain::job_statement::token_account;
use crate::ports::BackupStore;

/// A workspace id or job id fit for an object key.
fn safe(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The backup a job names: OltpProvision.backup_id, a UUID.
fn named_backup(p: &OltpProvision) -> Option<uuid::Uuid> {
    uuid::Uuid::parse_str(p.backup_id.trim()).ok()
}

/// Where a job's backups go (ADR-038 default, DB6):
/// `accounts/<account>/workspaces/<workspace>/oltp-backups/`, the account
/// read from the job's catalog token (the control plane signed it for
/// this job's tenant). A job whose token names no account (an older
/// control plane) keeps the layout before ADR-038:
/// `oltp-backups/<workspace>/`.
fn prefixes(job: &ClaimedJob) -> Result<Vec<String>, StepFailure> {
    let workspace = &job.spec.workspace_id;
    if !safe(workspace) {
        return Err(fatal("a backup needs a workspace id and a backup id"));
    }
    let legacy = format!("oltp-backups/{workspace}/");
    Ok(match token_account(job.spec.catalog_token.expose()) {
        Some(account) => vec![
            format!("accounts/{account}/workspaces/{workspace}/oltp-backups/"),
            legacy,
        ],
        None => vec![legacy],
    })
}

/// `<prefix><database>/<backup>.sql` under each place the backup may be,
/// the current layout first.
fn keys_of(job: &ClaimedJob, database: &str, backup: &str) -> Result<Vec<String>, StepFailure> {
    if !safe(backup) {
        return Err(fatal("a backup needs a workspace id and a backup id"));
    }
    Ok(prefixes(job)?
        .into_iter()
        .map(|prefix| format!("{prefix}{database}/{backup}.sql"))
        .collect())
}

/// The object key a backup is written to: its backup id, which is the dump
/// job's own id (an older control plane names none: the job id then).
pub(super) fn backup_key(job: &ClaimedJob, p: &OltpProvision) -> Result<String, StepFailure> {
    let backup = if p.backup_id.trim().is_empty() {
        job.job_id.clone()
    } else {
        named_backup(p)
            .ok_or_else(|| fatal("a backup names no valid backup id"))?
            .to_string()
    };
    let mut keys = keys_of(job, &p.database, &backup)?;
    Ok(keys.swap_remove(0))
}

/// The object keys of the backup a deletion job names: where it is written
/// now and where a backup taken before ADR-038 was (deleting a missing
/// object succeeds).
pub(super) fn deleted_keys(
    job: &ClaimedJob,
    p: &OltpProvision,
) -> Result<Vec<String>, StepFailure> {
    let backup = named_backup(p).ok_or_else(|| fatal("a backup deletion names no backup id"))?;
    keys_of(job, &p.database, &backup.to_string())
}

/// The ports a daily-use job needs.
pub(super) struct DailyJobs<'a> {
    pub admin: &'a dyn DatabaseAdmin,
    pub backups: &'a dyn BackupStore,
}

impl DailyJobs<'_> {
    pub async fn run(&self, job: &ClaimedJob, work_dir: &Path) -> Result<Value, StepFailure> {
        let p: &OltpProvision = job
            .spec
            .oltp_provision
            .as_ref()
            .ok_or_else(|| fatal("an oltp job carries no oltp_provision spec"))?;
        check_ident(&p.database).map_err(fatal)?;
        match job.spec.kind {
            JobKind::OltpState => {
                let ended = self.admin.set_connections(&p.database, !p.drop).await?;
                Ok(json!({ "kind": "oltp_state", "stopped": p.drop, "sessions_ended": ended }))
            }
            _ if p.drop => self.delete(job, p).await,
            _ => self.backup(job, p, work_dir).await,
        }
    }

    async fn delete(&self, job: &ClaimedJob, p: &OltpProvision) -> Result<Value, StepFailure> {
        for key in deleted_keys(job, p)? {
            self.backups.delete(&key).await.map_err(transient)?;
        }
        Ok(json!({ "kind": "oltp_backup", "deleted": true }))
    }

    async fn backup(
        &self,
        job: &ClaimedJob,
        p: &OltpProvision,
        work_dir: &Path,
    ) -> Result<Value, StepFailure> {
        let key = backup_key(job, p)?;
        tokio::fs::create_dir_all(work_dir)
            .await
            .map_err(transient)?;
        let dump = work_dir.join("backup.sql");
        let size = self.admin.dump(&p.database, &dump).await?;
        self.backups.put(&key, &dump).await.map_err(transient)?;
        Ok(json!({ "kind": "oltp_backup", "size_bytes": size }))
    }
}
