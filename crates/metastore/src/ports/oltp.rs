//! Repository port of operational Postgres records (business-spec oltp):
//! database instances, synced tables and change feeds of the calling
//! workspace. Part of the unit of work, so a record and the job it queues
//! commit together.

use async_trait::async_trait;
use uuid::Uuid;

use crate::domain::{ChangeFeed, DatabaseInstance, InstanceLevel, OltpCleanup, SyncedTable};
use lake_kernel::application::AppResult;
use lake_kernel::ports::StoredSubject;

#[async_trait]
pub trait OltpRepository: Send {
    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert_instance(&mut self, i: &DatabaseInstance) -> AppResult<()>;
    async fn instance_by_name(&mut self, name: &str) -> AppResult<Option<DatabaseInstance>>;
    async fn instance(&mut self, id: Uuid) -> AppResult<Option<DatabaseInstance>>;
    /// Instances ordered by name, strictly after `after`.
    async fn list_instances(
        &mut self,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<DatabaseInstance>>;
    async fn delete_instance(&mut self, id: Uuid) -> AppResult<bool>;
    /// Synced tables plus change feeds of the instance.
    async fn dependents(&mut self, instance: Uuid) -> AppResult<i64>;

    /// The instance's granted ACL rows (CAN_USE, CAN_MANAGE), by principal.
    async fn instance_acl(&mut self, instance: Uuid) -> AppResult<Vec<(String, InstanceLevel)>>;
    /// True when the row was new; `subject` is its tuple's subject.
    async fn instance_acl_add(
        &mut self,
        instance: Uuid,
        principal: &str,
        level: InstanceLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn instance_acl_remove(
        &mut self,
        instance: Uuid,
        principal: &str,
        level: InstanceLevel,
    ) -> AppResult<Option<StoredSubject>>;

    /// Record what a cleanup job drops, with the job (migration 0007).
    async fn insert_cleanup(&mut self, c: &OltpCleanup) -> AppResult<()>;
    /// The cleanup recorded for `job` in the calling workspace, if any.
    async fn cleanup(&mut self, job: Uuid) -> AppResult<Option<OltpCleanup>>;

    /// Fails with AlreadyExists on a duplicate target in the instance.
    async fn insert_synced(&mut self, t: &SyncedTable) -> AppResult<()>;
    async fn synced(&mut self, id: Uuid) -> AppResult<Option<SyncedTable>>;
    /// The instance's synced tables ordered by target table, after `after`.
    async fn list_synced(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<SyncedTable>>;
    /// Persists snapshot_id and last_job_id.
    async fn update_synced(&mut self, t: &SyncedTable) -> AppResult<()>;
    async fn delete_synced(&mut self, id: Uuid) -> AppResult<bool>;

    /// Mark synced table `synced_table` as the online table of feature table
    /// `feature_table` (phase 17, migration 0047); AlreadyExists when that
    /// feature table already has one in the workspace.
    async fn insert_online(
        &mut self,
        synced_table: Uuid,
        feature_table: Uuid,
        created_by: &str,
    ) -> AppResult<()>;
    /// The synced tables of the workspace's online tables, by source table.
    async fn online_tables(&mut self) -> AppResult<Vec<SyncedTable>>;
    /// The synced table of `feature_table`'s online table, if it has one.
    async fn online_table(&mut self, feature_table: Uuid) -> AppResult<Option<SyncedTable>>;

    /// Fails with AlreadyExists when the source or the lake table has a feed.
    async fn insert_feed(&mut self, f: &ChangeFeed) -> AppResult<()>;
    async fn feed(&mut self, id: Uuid) -> AppResult<Option<ChangeFeed>>;
    /// The instance's feeds ordered by source table, after `after`.
    async fn list_feeds(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<ChangeFeed>>;
    /// Persists last_job_id.
    async fn update_feed(&mut self, f: &ChangeFeed) -> AppResult<()>;
    async fn delete_feed(&mut self, id: Uuid) -> AppResult<bool>;
}
