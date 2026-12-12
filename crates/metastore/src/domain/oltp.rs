//! Operational Postgres as the control plane records it (business-spec oltp,
//! workspace_objects.database_instance, ADR-014): database instances, synced
//! tables (lake -> Postgres) and change feeds (Postgres -> lake). Names and
//! state only; the data plane holds every connection and every row.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use lake_kernel::domain::{DomainError, PermissionsChange};

/// workspace_objects.database_instance ladder; each level includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InstanceLevel {
    CanUse,
    CanManage,
    IsOwner,
}

impl InstanceLevel {
    pub const ALL: [InstanceLevel; 3] = [
        InstanceLevel::CanUse,
        InstanceLevel::CanManage,
        InstanceLevel::IsOwner,
    ];

    pub fn name(self) -> &'static str {
        match self {
            InstanceLevel::CanUse => "CAN_USE",
            InstanceLevel::CanManage => "CAN_MANAGE",
            InstanceLevel::IsOwner => "IS_OWNER",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().replace(' ', "_").to_ascii_uppercase();
        InstanceLevel::ALL
            .into_iter()
            .find(|l| l.name() == norm)
            .ok_or_else(|| DomainError::Invalid(format!("unknown instance level {raw:?}")))
    }

    /// Relation a grant of this level writes; IS_OWNER is ownership, not a
    /// grant (business-spec workspace_objects database_instance).
    pub fn grant_relation(self) -> Result<String, DomainError> {
        match self {
            InstanceLevel::IsOwner => Err(DomainError::Invalid(
                "IS_OWNER is set by ownership transfer, not granted".into(),
            )),
            l => Ok(format!("g_{}", l.name().to_ascii_lowercase())),
        }
    }

    /// The can_* relation of authz/model.fga (database_instance).
    pub fn check_relation(self) -> String {
        match self {
            InstanceLevel::CanUse => "can_use".into(),
            InstanceLevel::CanManage => "can_manage".into(),
            InstanceLevel::IsOwner => "can_own".into(),
        }
    }
}

/// Parse one ACL change of a database instance; IS_OWNER is refused.
pub fn instance_change(
    principal: &str,
    add: &[String],
    remove: &[String],
) -> Result<PermissionsChange<InstanceLevel>, DomainError> {
    PermissionsChange::parse_with(principal, add, remove, |s| {
        let l = InstanceLevel::parse(s)?;
        l.grant_relation()?;
        Ok(l)
    })
}

/// A plain Postgres name: `[a-z_][a-z0-9_]*`, at most 63 bytes. The data
/// plane quotes it, but only names that need no case folding are accepted.
fn check_pg_ident(name: &str, what: &str) -> Result<(), DomainError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if first_ok && rest_ok && name.len() <= 63 {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "{what} {name:?} must be lowercase letters, digits and underscores (at most 63)"
        )))
    }
}

/// A Postgres `schema.table`; a bare table name means `public.<table>`.
pub fn pg_table(raw: &str) -> Result<String, DomainError> {
    let (schema, table) = raw.split_once('.').unwrap_or(("public", raw));
    check_pg_ident(schema, "Postgres schema")?;
    check_pg_ident(table, "Postgres table")?;
    Ok(format!("{schema}.{table}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceState {
    /// Its database is being created in the data plane.
    Provisioning,
    Available,
    /// Phase 8 (setDatabaseInstanceState): connections are being refused
    /// and ended; then STOPPED until started again (STARTING).
    Stopping,
    Stopped,
    Starting,
}

impl InstanceState {
    pub fn as_str(self) -> &'static str {
        match self {
            InstanceState::Provisioning => "PROVISIONING",
            InstanceState::Available => "AVAILABLE",
            InstanceState::Stopping => "STOPPING",
            InstanceState::Stopped => "STOPPED",
            InstanceState::Starting => "STARTING",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "PROVISIONING" => Ok(InstanceState::Provisioning),
            "AVAILABLE" => Ok(InstanceState::Available),
            "STOPPING" => Ok(InstanceState::Stopping),
            "STOPPED" => Ok(InstanceState::Stopped),
            "STARTING" => Ok(InstanceState::Starting),
            _ => Err(DomainError::Invalid(format!(
                "unknown instance state {raw:?}"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatabaseInstance {
    pub id: Uuid,
    pub workspace_id: Uuid,
    /// Unique in the workspace.
    pub name: String,
    pub owner: String,
    pub state: InstanceState,
    pub last_job_id: Uuid,
    pub created_at: DateTime<Utc>,
    /// Phase 8: CU_1, CU_2, CU_4 or CU_8 (crate::domain::oltp_daily).
    pub capacity: String,
    /// Phase 8: how long scheduled backups are kept.
    pub backup_retention_days: i32,
}

impl DatabaseInstance {
    /// Instance names follow Postgres names, so tools can show them as-is.
    pub fn check_name(name: &str) -> Result<(), DomainError> {
        check_pg_ident(name, "database instance name")
    }

    /// The Postgres database behind the instance: `db_<id without dashes>`.
    /// Derived from the id, not the name, because one server holds the
    /// instances of every workspace and names are unique per workspace only.
    pub fn database(&self) -> String {
        database_of(self.id)
    }
}

/// `db_<instance id without dashes>` (DatabaseInstance::database).
pub fn database_of(instance: Uuid) -> String {
    format!("db_{}", instance.simple())
}

/// `noddle_feed_<feed id without dashes>`: the logical replication slot and
/// the publication of a change feed.
pub fn slot_of(feed: Uuid) -> String {
    format!("noddle_feed_{}", feed.simple())
}

/// What a cleanup job drops, recorded by the service that deleted the record
/// in the same unit of work as the job (migration 0007). The scheduler builds
/// a drop's agent spec from this, never from the job payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OltpCleanup {
    pub job_id: Uuid,
    pub workspace_id: Uuid,
    pub target: CleanupTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CleanupTarget {
    /// Drop the synced table's Postgres table (`schema.table`).
    SyncedTable {
        synced_table_id: Uuid,
        instance_id: Uuid,
        target_table: String,
    },
    /// Drop the feed's slot and publication on its source table.
    ChangeFeed {
        change_feed_id: Uuid,
        instance_id: Uuid,
        source_table: String,
    },
    /// Drop the instance's database.
    Instance { instance_id: Uuid },
}

impl CleanupTarget {
    pub fn instance_id(&self) -> Uuid {
        match self {
            CleanupTarget::SyncedTable { instance_id, .. }
            | CleanupTarget::ChangeFeed { instance_id, .. }
            | CleanupTarget::Instance { instance_id } => *instance_id,
        }
    }

    /// The job kind that runs this cleanup.
    pub fn kind(&self) -> super::JobKind {
        match self {
            CleanupTarget::SyncedTable { .. } => super::JobKind::SyncTable,
            CleanupTarget::ChangeFeed { .. } => super::JobKind::ChangeFeed,
            CleanupTarget::Instance { .. } => super::JobKind::OltpProvision,
        }
    }
}

/// business-spec oltp.synced_table_modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncMode {
    /// Pinned to the snapshot it was created at.
    Snapshot,
    /// Moves to the current snapshot on each refresh.
    Triggered,
}

impl SyncMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncMode::Snapshot => "SNAPSHOT",
            SyncMode::Triggered => "TRIGGERED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "SNAPSHOT" => Ok(SyncMode::Snapshot),
            "TRIGGERED" => Ok(SyncMode::Triggered),
            _ => Err(DomainError::Invalid(format!(
                "mode must be SNAPSHOT or TRIGGERED, not {raw:?}"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SyncedTable {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub instance_id: Uuid,
    pub source_table_id: Uuid,
    /// catalog.schema.table when created.
    pub source_table: String,
    /// Postgres schema.table, unique in the instance.
    pub target_table: String,
    pub mode: SyncMode,
    /// Snapshot the latest queued copy is pinned to.
    pub snapshot_id: i64,
    /// Snapshot the Postgres table holds (set when a copy succeeds).
    pub synced_snapshot_id: Option<i64>,
    pub last_job_id: Uuid,
    /// Its jobs run as this principal.
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub synced_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeFeed {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub instance_id: Uuid,
    /// Postgres schema.table with a primary key, unique in the instance.
    pub source_table: String,
    /// The lake table; at most one feed per table.
    pub target_table_id: Uuid,
    /// catalog.schema.table when created.
    pub target_table: String,
    pub last_job_id: Uuid,
    /// End LSN of the last source transaction a run reported applied.
    pub applied_lsn: Option<String>,
    /// Its runs act as this principal.
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

impl ChangeFeed {
    /// The logical replication slot and publication of the feed.
    pub fn slot_name(&self) -> String {
        slot_of(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_names() {
        assert_eq!(
            InstanceLevel::parse("can use").unwrap(),
            InstanceLevel::CanUse
        );
        assert_eq!(InstanceLevel::IsOwner.check_relation(), "can_own");
        assert!(InstanceLevel::parse("CAN_VIEW").is_err());
        assert_eq!(pg_table("orders").unwrap(), "public.orders");
        assert_eq!(pg_table("app.orders").unwrap(), "app.orders");
        for bad in ["Orders", "a.b.c", "a-b", "", "x;drop"] {
            assert!(pg_table(bad).is_err(), "{bad}");
        }
        assert!(DatabaseInstance::check_name("app_db").is_ok());
        assert!(DatabaseInstance::check_name("App").is_err());
        assert_eq!(SyncMode::parse("triggered").unwrap(), SyncMode::Triggered);
    }

    // covers("AC-OLTP-05")
    #[test]
    fn instance_grants_write_g_relations_and_never_is_owner() {
        assert_eq!(InstanceLevel::CanUse.grant_relation().unwrap(), "g_can_use");
        assert_eq!(
            InstanceLevel::CanManage.grant_relation().unwrap(),
            "g_can_manage"
        );
        assert!(InstanceLevel::IsOwner.grant_relation().is_err());
        let c = instance_change("g", &["can use".into()], &[]).unwrap();
        assert_eq!(c.add, vec![InstanceLevel::CanUse]);
        for bad in ["IS_OWNER", "CAN_VIEW"] {
            assert!(instance_change("bob", &[bad.into()], &[]).is_err());
            assert!(instance_change("bob", &[], &[bad.into()]).is_err());
        }
        assert!(instance_change(" ", &[], &[]).is_err());
    }

    #[test]
    fn physical_names_come_from_ids() {
        let id = Uuid::from_u128(0xab);
        let feed = ChangeFeed {
            id,
            workspace_id: id,
            instance_id: id,
            source_table: "public.t".into(),
            target_table_id: id,
            target_table: "c.s.t".into(),
            last_job_id: id,
            applied_lsn: None,
            created_by: "a".into(),
            created_at: Utc::now(),
        };
        assert_eq!(
            feed.slot_name(),
            "noddle_feed_000000000000000000000000000000ab"
        );
        assert!(feed.slot_name().len() <= 63);
    }
}
