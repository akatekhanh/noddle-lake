//! The scheduler's view of internal jobs (agent.proto ServeCopy, SyncTable,
//! ChangeFeed, OltpProvision): the spec a granted claim hands the agent, the
//! re-checks made at claim time, and what a success changes.
//!
//! The spec is rebuilt at claim time from the record the job belongs to,
//! looked up in the job's own workspace: the instance's database, the synced
//! table's or feed's tables, slot and publication, the mart's target table.
//! A cleanup job (its record already deleted) is rebuilt from the
//! oltp_cleanups row its service wrote with it. The stored payload only
//! names the record and the pinned snapshot; names in it are never used
//! (security review 2026-12-11, finding 1).

use serde_json::Value;
use uuid::Uuid;

use crate::application::{AppError, AppResult, Core, resolve};
use crate::domain::oltp::{database_of, slot_of};
use crate::domain::tuple::{object, user};
use crate::domain::{
    AuthzKind, CleanupTarget, Job, JobKind, OltpCleanup, RelationTuple, SyncedTable, TableFullName,
    Tenant,
};
use crate::ports::{Completion, Consistency, UnitOfWork};

/// A serve_copy job's pinned copy (ADR-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServeCopySpec {
    pub mart_id: String,
    pub source_table: String,
    pub snapshot_id: i64,
    pub target_table: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncTableSpec {
    pub synced_table_id: String,
    pub source_table: String,
    pub snapshot_id: i64,
    /// The Postgres database of the instance.
    pub database: String,
    pub target_table: String,
    /// Drop the Postgres table instead of copying (the synced table was deleted).
    pub drop: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeFeedSpec {
    pub change_feed_id: String,
    pub database: String,
    pub source_table: String,
    pub target_table: String,
    pub slot_name: String,
    /// Drop the slot and publication instead of applying (the feed was deleted).
    pub drop: bool,
    /// Copy the source's existing rows first (first run of a new feed).
    pub backfill: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OltpProvisionSpec {
    pub database: String,
    pub drop: bool,
}

/// The agent spec of an internal job, rebuilt from its record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InternalSpec {
    /// The lake catalog the job reads or writes (empty for Postgres-only work).
    pub catalog: String,
    pub serve_copy: Option<ServeCopySpec>,
    pub sync_table: Option<SyncTableSpec>,
    pub change_feed: Option<ChangeFeedSpec>,
    pub oltp_provision: Option<OltpProvisionSpec>,
}

/// Outcome of rebuilding an internal job's spec at claim time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rebuilt {
    Granted(Box<InternalSpec>),
    /// Why the job can never run; the claim fails it for good.
    Refused(String),
}

fn flag(payload: &Value, key: &str) -> bool {
    payload.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn uuid(payload: &Value, key: &str) -> Option<Uuid> {
    Uuid::parse_str(payload.get(key)?.as_str()?).ok()
}

/// The snapshot the job was queued at, else the record's latest.
fn pinned(job: &Job, record: i64) -> i64 {
    job.payload
        .get("snapshot_id")
        .and_then(Value::as_i64)
        .unwrap_or(record)
}

/// `catalog` of `catalog.schema.table`.
fn catalog_of(full_name: &str) -> String {
    full_name.split('.').next().unwrap_or_default().to_string()
}

fn refused(why: impl Into<String>) -> AppResult<Rebuilt> {
    Ok(Rebuilt::Refused(why.into()))
}

fn tenant_of(job: &Job) -> Tenant {
    Tenant {
        account_id: Tenant::dev().account_id,
        workspace_id: job.workspace_id,
    }
}

/// The spec of an internal job, from its record in the job's workspace, or
/// why it can never run: its record is gone (a copy or apply queued before a
/// delete cannot recreate what the cleanup drops), or a sync_table run fails
/// its re-check (`sync_refusal`).
pub async fn rebuild(core: &Core, job: &Job) -> AppResult<Rebuilt> {
    let mut uow = core.begin(tenant_of(job)).await?;
    if let Some(cleanup) = uow.oltp().cleanup(job.id).await? {
        return Ok(cleanup_spec(job, &cleanup));
    }
    match job.kind {
        JobKind::ServeCopy => serve_copy(uow.as_mut(), job).await,
        JobKind::SyncTable => sync_table(core, uow.as_mut(), job).await,
        JobKind::ChangeFeed => change_feed(uow.as_mut(), job).await,
        JobKind::OltpProvision => provision(uow.as_mut(), job).await,
        other => refused(format!("{} is not an internal job kind", other.as_str())),
    }
}

/// A cleanup drops only what its service recorded when it deleted the record.
fn cleanup_spec(job: &Job, c: &OltpCleanup) -> Rebuilt {
    if c.workspace_id != job.workspace_id || c.target.kind() != job.kind {
        return Rebuilt::Refused("the cleanup record does not belong to this job".into());
    }
    let database = database_of(c.target.instance_id());
    let mut spec = InternalSpec::default();
    match &c.target {
        CleanupTarget::SyncedTable {
            synced_table_id,
            target_table,
            ..
        } => {
            spec.sync_table = Some(SyncTableSpec {
                synced_table_id: synced_table_id.to_string(),
                source_table: String::new(),
                snapshot_id: -1,
                database,
                target_table: target_table.clone(),
                drop: true,
            });
        }
        CleanupTarget::ChangeFeed {
            change_feed_id,
            source_table,
            ..
        } => {
            spec.change_feed = Some(ChangeFeedSpec {
                change_feed_id: change_feed_id.to_string(),
                database,
                source_table: source_table.clone(),
                target_table: String::new(),
                slot_name: slot_of(*change_feed_id),
                drop: true,
                backfill: false,
            });
        }
        CleanupTarget::Instance { .. } => {
            spec.oltp_provision = Some(OltpProvisionSpec {
                database,
                drop: true,
            });
        }
    }
    Rebuilt::Granted(Box::new(spec))
}

async fn serve_copy(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Rebuilt> {
    let Some(id) = uuid(&job.payload, "mart_id") else {
        return refused("the serve_copy job names no mart");
    };
    let mart = uow.marts().get(id).await?;
    let Some(mart) = mart.filter(|m| m.workspace_id == job.workspace_id) else {
        return refused("the mart of this job was deleted");
    };
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: catalog_of(&mart.source_table),
        serve_copy: Some(ServeCopySpec {
            mart_id: mart.id.to_string(),
            source_table: mart.source_table.clone(),
            snapshot_id: pinned(job, mart.snapshot_id),
            target_table: mart.name.clone(),
        }),
        ..InternalSpec::default()
    })))
}

async fn sync_table(core: &Core, uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Rebuilt> {
    let synced = match uuid(&job.payload, "synced_table_id") {
        Some(id) => uow.oltp().synced(id).await?,
        None => None,
    };
    let Some(synced) = synced.filter(|s| s.workspace_id == job.workspace_id) else {
        return refused("the synced table of this job was deleted");
    };
    let Some(instance) = uow.oltp().instance(synced.instance_id).await? else {
        return refused("the database instance of this job was deleted");
    };
    if let Some(why) = sync_refusal(core, uow, job, &synced).await? {
        return refused(why);
    }
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: catalog_of(&synced.source_table),
        sync_table: Some(SyncTableSpec {
            synced_table_id: synced.id.to_string(),
            source_table: synced.source_table.clone(),
            snapshot_id: pinned(job, synced.snapshot_id),
            database: instance.database(),
            target_table: synced.target_table.clone(),
            drop: false,
        }),
        ..InternalSpec::default()
    })))
}

async fn change_feed(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Rebuilt> {
    let feed = match uuid(&job.payload, "change_feed_id") {
        Some(id) => uow.oltp().feed(id).await?,
        None => None,
    };
    let Some(feed) = feed.filter(|f| f.workspace_id == job.workspace_id) else {
        return refused("the change feed of this job was deleted");
    };
    let Some(instance) = uow.oltp().instance(feed.instance_id).await? else {
        return refused("the database instance of this job was deleted");
    };
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog: catalog_of(&feed.target_table),
        change_feed: Some(ChangeFeedSpec {
            change_feed_id: feed.id.to_string(),
            database: instance.database(),
            source_table: feed.source_table.clone(),
            target_table: feed.target_table.clone(),
            slot_name: feed.slot_name(),
            drop: false,
            backfill: flag(&job.payload, "backfill"),
        }),
        ..InternalSpec::default()
    })))
}

async fn provision(uow: &mut dyn UnitOfWork, job: &Job) -> AppResult<Rebuilt> {
    let instance = match uuid(&job.payload, "instance_id") {
        Some(id) => uow.oltp().instance(id).await?,
        None => None,
    };
    let Some(instance) = instance.filter(|i| i.workspace_id == job.workspace_id) else {
        return refused("the database instance of this job was deleted");
    };
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        oltp_provision: Some(OltpProvisionSpec {
            database: instance.database(),
            drop: false,
        }),
        ..InternalSpec::default()
    })))
}

/// A sync_table run (business-spec oltp): the table the export will read -
/// the synced table's source, resolved by name as the agent resolves it -
/// must still be the one the synced table was created from; its run-as
/// principal (the creator) must still hold MANAGE on it; and it must still
/// have no row filter or column mask. A refresh by another CAN_MANAGE
/// holder cannot make this check itself, because it acts for the caller.
async fn sync_refusal(
    core: &Core,
    uow: &mut dyn UnitOfWork,
    job: &Job,
    synced: &SyncedTable,
) -> AppResult<Option<String>> {
    let name = TableFullName::parse(&synced.source_table)?;
    let table = match resolve::table_by_name(uow, &name, false).await {
        Ok((_, _, t)) => t,
        Err(AppError::NotFound(..)) => {
            return Ok(Some(
                "the source table of this synced table no longer exists".into(),
            ));
        }
        Err(e) => return Err(e),
    };
    if table.id != synced.source_table_id {
        return Ok(Some(
            "the source table was replaced since the synced table was created".into(),
        ));
    }
    let tuple = RelationTuple::new(
        user(&job.run_as),
        "can_manage",
        object(AuthzKind::Table, table.id),
    );
    let context = [RelationTuple::caller(&job.run_as, job.workspace_id)];
    let manage = core
        .deps
        .authorizer
        .check(&tuple, &context, Consistency::HigherConsistency)
        .await?;
    if !manage {
        return Ok(Some(format!(
            "PERMISSION_DENIED: {} no longer has MANAGE on the source table.",
            job.run_as
        )));
    }
    if uow.policies().table_policies(table.id).await?.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        "PERMISSION_DENIED: the source table has a row filter or column mask and cannot be synced to Postgres."
            .into(),
    ))
}

/// What a succeeded OLTP job changes: the snapshot a synced table holds,
/// an instance's availability, a feed's applied LSN (from the agent's result).
/// A cleanup (drop) job changes no record: its record is already gone. The
/// effect names the job's own record; the queue applies it only within the
/// job's workspace.
pub fn completion(job: &Job) -> Option<Completion> {
    let p = &job.payload;
    if flag(p, "drop") {
        return None;
    }
    match job.kind {
        JobKind::SyncTable => Some(Completion::Synced {
            synced_table_id: uuid(p, "synced_table_id")?,
            snapshot_id: p.get("snapshot_id")?.as_i64()?,
        }),
        JobKind::OltpProvision => Some(Completion::Provisioned {
            instance_id: uuid(p, "instance_id")?,
        }),
        JobKind::ChangeFeed => {
            let lsn = job.result.as_ref()?.get("lsn")?.as_str()?;
            let valid = lsn.split_once('/').is_some_and(|(hi, lo)| {
                u32::from_str_radix(hi, 16).is_ok() && u32::from_str_radix(lo, 16).is_ok()
            });
            let change_feed_id = uuid(p, "change_feed_id")?;
            valid.then(|| Completion::FeedApplied {
                change_feed_id,
                lsn: lsn.to_string(),
            })
        }
        _ => None,
    }
}
