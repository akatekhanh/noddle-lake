//! The scheduler's view of OLTP jobs: the spec a granted claim hands the
//! agent (agent.proto SyncTable, ChangeFeed, OltpProvision), the re-check
//! made at claim time, and what a success changes.

use serde_json::Value;
use uuid::Uuid;

use crate::application::{AppResult, Core};
use crate::domain::tuple::{object, user};
use crate::domain::{AuthzKind, Job, JobKind, RelationTuple, Tenant};
use crate::ports::{Completion, Consistency};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncTableSpec {
    pub synced_table_id: String,
    pub source_table: String,
    pub snapshot_id: i64,
    /// The Postgres database of the instance.
    pub database: String,
    pub target_table: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeFeedSpec {
    pub change_feed_id: String,
    pub database: String,
    pub source_table: String,
    pub target_table: String,
    pub slot_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OltpProvisionSpec {
    pub database: String,
    pub drop: bool,
}

fn text(payload: &Value, key: &str) -> String {
    payload
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn uuid(payload: &Value, key: &str) -> Option<Uuid> {
    Uuid::parse_str(payload.get(key)?.as_str()?).ok()
}

pub fn sync_table_spec(job: &Job) -> Option<SyncTableSpec> {
    let p = &job.payload;
    (job.kind == JobKind::SyncTable).then(|| SyncTableSpec {
        synced_table_id: text(p, "synced_table_id"),
        source_table: text(p, "source_table"),
        snapshot_id: p.get("snapshot_id").and_then(Value::as_i64).unwrap_or(-1),
        database: text(p, "database"),
        target_table: text(p, "target_table"),
    })
}

pub fn change_feed_spec(job: &Job) -> Option<ChangeFeedSpec> {
    let p = &job.payload;
    (job.kind == JobKind::ChangeFeed).then(|| ChangeFeedSpec {
        change_feed_id: text(p, "change_feed_id"),
        database: text(p, "database"),
        source_table: text(p, "source_table"),
        target_table: text(p, "target_table"),
        slot_name: text(p, "slot_name"),
    })
}

pub fn provision_spec(job: &Job) -> Option<OltpProvisionSpec> {
    let p = &job.payload;
    (job.kind == JobKind::OltpProvision).then(|| OltpProvisionSpec {
        database: text(p, "database"),
        drop: p.get("drop").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// What a succeeded OLTP job changes: the snapshot a synced table holds,
/// an instance's availability, a feed's applied LSN (from the agent's result).
pub fn completion(job: &Job) -> Option<Completion> {
    let p = &job.payload;
    match job.kind {
        JobKind::SyncTable => Some(Completion::Synced {
            synced_table_id: uuid(p, "synced_table_id")?,
            snapshot_id: p.get("snapshot_id")?.as_i64()?,
        }),
        JobKind::OltpProvision if !p.get("drop").and_then(Value::as_bool).unwrap_or(false) => {
            Some(Completion::Provisioned {
                instance_id: uuid(p, "instance_id")?,
            })
        }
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

/// Claim-time re-check of a sync_table job (business-spec oltp): its run-as
/// principal (the creator) must still hold MANAGE on the source, and the
/// source must still have no row filter or column mask. Returns why it is
/// refused, or None. A refresh by another CAN_MANAGE holder cannot make this
/// check itself, because it acts for the caller.
pub async fn refusal(core: &Core, job: &Job) -> AppResult<Option<String>> {
    if job.kind != JobKind::SyncTable {
        return Ok(None);
    }
    let Some(table) = uuid(&job.payload, "source_table_id") else {
        return Ok(Some("sync_table job names no source table".into()));
    };
    let tuple = RelationTuple::new(
        user(&job.run_as),
        "can_manage",
        object(AuthzKind::Table, table),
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
    let tenant = Tenant {
        account_id: Tenant::dev().account_id,
        workspace_id: job.workspace_id,
    };
    let mut uow = core.begin(tenant).await?;
    if uow.policies().table_policies(table).await?.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        "PERMISSION_DENIED: the source table has a row filter or column mask and cannot be synced to Postgres."
            .into(),
    ))
}
