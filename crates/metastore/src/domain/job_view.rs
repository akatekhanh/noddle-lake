//! A job as its readers see it (listJobs, getJob): the public payload, the
//! caller's ACL level, and the key jobs are listed by (newest first).

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

use super::{AclLevel, Job, JobKind, JobStatus};

/// A job and the caller's highest level on it (None: seen only as WORKSPACE_ADMIN).
#[derive(Clone, Debug, PartialEq)]
pub struct JobView {
    pub job: Job,
    pub caller_level: Option<AclLevel>,
}

impl JobView {
    /// The payload with only the fields readers may see (JobPayload).
    pub fn payload(&self) -> Value {
        public_payload(self.job.kind, &self.job.payload)
    }
}

/// What the caller holds on one job, as the authorizer answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub owner: bool,
    pub manage: bool,
    pub manage_run: bool,
    pub view: bool,
}

impl Held {
    /// The top of the ladder CAN_VIEW < CAN_MANAGE_RUN < CAN_MANAGE < IS_OWNER.
    pub fn highest(self) -> Option<AclLevel> {
        if self.owner {
            Some(AclLevel::IsOwner)
        } else if self.manage {
            Some(AclLevel::CanManage)
        } else if self.manage_run {
            Some(AclLevel::CanManageRun)
        } else if self.view {
            Some(AclLevel::CanView)
        } else {
            None
        }
    }
}

/// Position in the listing order: created_at, then id, both descending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobKey {
    pub created_at: DateTime<Utc>,
    pub id: Uuid,
}

impl JobKey {
    pub fn of(job: &Job) -> Self {
        JobKey {
            created_at: job.created_at,
            id: job.id,
        }
    }

    /// `<created_at in microseconds>:<id>`; microseconds is what Postgres keeps.
    pub fn encode(&self) -> String {
        format!("{}:{}", self.created_at.timestamp_micros(), self.id)
    }

    pub fn decode(raw: &str) -> Result<Self, DomainError> {
        let bad = || DomainError::Invalid("malformed page_token".into());
        let (micros, id) = raw.split_once(':').ok_or_else(bad)?;
        let micros: i64 = micros.parse().map_err(|_| bad())?;
        Ok(JobKey {
            created_at: DateTime::from_timestamp_micros(micros).ok_or_else(bad)?,
            id: Uuid::parse_str(id).map_err(|_| bad())?,
        })
    }
}

/// One listJobs fetch: jobs strictly after `after`, optionally in one state.
#[derive(Clone, Debug, PartialEq)]
pub struct JobQuery {
    pub status: Option<JobStatus>,
    pub after: Option<JobKey>,
    pub limit: usize,
}

/// The payload fields readers see for each kind an agent runs; None = the
/// kind's payload is free-form and returned as submitted.
fn visible_fields(kind: JobKind) -> Option<&'static [&'static str]> {
    match kind {
        JobKind::Sql => Some(&["catalog", "sql"]),
        JobKind::ServeCopy => Some(&[
            "mart_id",
            "catalog",
            "source_table",
            "snapshot_id",
            "target_table",
            "target_database",
        ]),
        JobKind::SyncTable => Some(&[
            "synced_table_id",
            "catalog",
            "source_table",
            "source_table_id",
            "snapshot_id",
            "database",
            "target_table",
            "drop",
        ]),
        JobKind::ChangeFeed => Some(&[
            "change_feed_id",
            "catalog",
            "database",
            "source_table",
            "target_table",
            "slot_name",
            "drop",
            "backfill",
        ]),
        JobKind::OltpProvision => Some(&["instance_id", "database", "drop"]),
        JobKind::SystemExport => Some(&["catalog", "system_table", "from_cursor", "to_cursor"]),
        JobKind::VectorSync => Some(&["index_id", "catalog", "source_table", "snapshot_id"]),
        JobKind::StreamIngest => Some(&[
            "connection",
            "topics",
            "target_table",
            "format",
            "starting_offsets",
            "max_records",
        ]),
        JobKind::WorkspacePurge => Some(&["workspace_id", "serving"]),
        JobKind::Evaluation => Some(&["evaluation_run_id", "catalog", "source_table"]),
        _ => None,
    }
}

/// The payload a reader sees: an object always, and for agent kinds only the
/// documented fields of the kind, so nothing internal can leak through it.
pub fn public_payload(kind: JobKind, payload: &Value) -> Value {
    let Some(fields) = payload.as_object() else {
        return Value::Object(Map::new());
    };
    let Some(visible) = visible_fields(kind) else {
        return Value::Object(fields.clone());
    };
    let kept = fields
        .iter()
        .filter(|(k, _)| visible.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Value::Object(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_round_trip_and_reject_garbage() {
        let key = JobKey {
            created_at: DateTime::from_timestamp_micros(1_765_000_000_123_456).unwrap(),
            id: Uuid::from_u128(7),
        };
        assert_eq!(JobKey::decode(&key.encode()).unwrap(), key);
        for bad in [
            "",
            "x",
            "1:",
            ":00000000-0000-0000-0000-000000000007",
            "1:nope",
        ] {
            assert!(JobKey::decode(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn agent_payloads_keep_only_their_documented_fields() {
        let p = json!({ "catalog": "c", "sql": "SELECT 1", "internal": "x" });
        assert_eq!(
            public_payload(JobKind::Sql, &p),
            json!({ "catalog": "c", "sql": "SELECT 1" })
        );
        let free = json!({ "anything": [1, 2] });
        assert_eq!(public_payload(JobKind::Transform, &free), free);
        assert_eq!(public_payload(JobKind::Ingest, &Value::Null), json!({}));
    }

    #[test]
    fn the_highest_level_wins() {
        let mut h = Held::default();
        assert_eq!(h.highest(), None);
        h.view = true;
        assert_eq!(h.highest(), Some(AclLevel::CanView));
        h.manage_run = true;
        assert_eq!(h.highest(), Some(AclLevel::CanManageRun));
        h.manage = true;
        assert_eq!(h.highest(), Some(AclLevel::CanManage));
        h.owner = true;
        assert_eq!(h.highest(), Some(AclLevel::IsOwner));
    }
}
