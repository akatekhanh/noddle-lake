//! OltpRepository: database instances, synced tables and change feeds of the
//! calling workspace (migrations 0004 and 0005; RLS scopes every statement).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, cleanups, db_err};
use crate::domain::{
    ChangeFeed, DatabaseInstance, InstanceLevel, InstanceState, OltpCleanup, SyncMode, SyncedTable,
};
use crate::ports::OltpRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::DomainError;
use lake_kernel::ports::StoredSubject;

fn corrupt(e: DomainError) -> AppError {
    AppError::internal(format!("stored OLTP row is invalid: {e}"))
}

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[derive(sqlx::FromRow)]
struct InstanceRow {
    id: Uuid,
    workspace_id: Uuid,
    name: String,
    owner: String,
    state: String,
    last_job_id: Uuid,
    created_at: DateTime<Utc>,
    capacity: String,
    backup_retention_days: i32,
}

impl InstanceRow {
    fn into_domain(self) -> AppResult<DatabaseInstance> {
        Ok(DatabaseInstance {
            id: self.id,
            workspace_id: self.workspace_id,
            name: self.name,
            owner: self.owner,
            state: InstanceState::parse(&self.state).map_err(corrupt)?,
            last_job_id: self.last_job_id,
            created_at: self.created_at,
            capacity: self.capacity,
            backup_retention_days: self.backup_retention_days,
        })
    }
}

const INSTANCE_COLS: &str = "id, workspace_id, name, owner, state, last_job_id, created_at, \
     capacity, backup_retention_days";

#[derive(sqlx::FromRow)]
pub(super) struct SyncedRow {
    id: Uuid,
    workspace_id: Uuid,
    instance_id: Uuid,
    source_table_id: Uuid,
    source_table: String,
    target_table: String,
    mode: String,
    snapshot_id: i64,
    synced_snapshot_id: Option<i64>,
    last_job_id: Uuid,
    created_by: String,
    created_at: DateTime<Utc>,
    synced_at: Option<DateTime<Utc>>,
}

impl SyncedRow {
    pub(super) fn into_domain(self) -> AppResult<SyncedTable> {
        Ok(SyncedTable {
            id: self.id,
            workspace_id: self.workspace_id,
            instance_id: self.instance_id,
            source_table_id: self.source_table_id,
            source_table: self.source_table,
            target_table: self.target_table,
            mode: SyncMode::parse(&self.mode).map_err(corrupt)?,
            snapshot_id: self.snapshot_id,
            synced_snapshot_id: self.synced_snapshot_id,
            last_job_id: self.last_job_id,
            created_by: self.created_by,
            created_at: self.created_at,
            synced_at: self.synced_at,
        })
    }
}

pub(super) const SYNCED_COLS: &str = "id, workspace_id, instance_id, source_table_id, source_table, target_table, mode, \
     snapshot_id, synced_snapshot_id, last_job_id, created_by, created_at, synced_at";

#[derive(sqlx::FromRow)]
struct FeedRow {
    id: Uuid,
    workspace_id: Uuid,
    instance_id: Uuid,
    source_table: String,
    target_table_id: Uuid,
    target_table: String,
    last_job_id: Uuid,
    applied_lsn: Option<String>,
    created_by: String,
    created_at: DateTime<Utc>,
}

impl From<FeedRow> for ChangeFeed {
    fn from(r: FeedRow) -> Self {
        ChangeFeed {
            id: r.id,
            workspace_id: r.workspace_id,
            instance_id: r.instance_id,
            source_table: r.source_table,
            target_table_id: r.target_table_id,
            target_table: r.target_table,
            last_job_id: r.last_job_id,
            applied_lsn: r.applied_lsn,
            created_by: r.created_by,
            created_at: r.created_at,
        }
    }
}

const FEED_COLS: &str = "id, workspace_id, instance_id, source_table, target_table_id, target_table, \
     last_job_id, applied_lsn, created_by, created_at";

impl PgUnitOfWork {
    async fn instance_where(
        &mut self,
        clause: &str,
        key: &str,
    ) -> AppResult<Option<DatabaseInstance>> {
        let sql = format!("SELECT {INSTANCE_COLS} FROM database_instances WHERE {clause}");
        let row: Option<InstanceRow> = sqlx::query_as(&sql)
            .bind(key)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(InstanceRow::into_domain).transpose()
    }

    async fn delete_from(&mut self, table: &str, id: Uuid) -> AppResult<bool> {
        let sql = format!("DELETE FROM {table} WHERE id = $1");
        let done = sqlx::query(&sql)
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }
}

#[async_trait]
impl OltpRepository for PgUnitOfWork {
    async fn insert_instance(&mut self, i: &DatabaseInstance) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO database_instances (id, account_id, workspace_id, name, owner, state, \
             last_job_id, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(i.id)
        .bind(self.tenant.account_id)
        .bind(i.workspace_id)
        .bind(&i.name)
        .bind(&i.owner)
        .bind(i.state.as_str())
        .bind(i.last_job_id)
        .bind(i.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn instance_by_name(&mut self, name: &str) -> AppResult<Option<DatabaseInstance>> {
        self.instance_where("name = $1", name).await
    }

    async fn instance(&mut self, id: Uuid) -> AppResult<Option<DatabaseInstance>> {
        self.instance_where("id = $1::uuid", &id.to_string()).await
    }

    async fn list_instances(
        &mut self,
        after: Option<&str>,
        n: usize,
    ) -> AppResult<Vec<DatabaseInstance>> {
        let sql = format!(
            "SELECT {INSTANCE_COLS} FROM database_instances \
             WHERE ($1::text IS NULL OR name COLLATE \"C\" > $1) ORDER BY name COLLATE \"C\" LIMIT $2"
        );
        let rows: Vec<InstanceRow> = sqlx::query_as(&sql)
            .bind(after)
            .bind(limit(n))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(InstanceRow::into_domain).collect()
    }

    async fn delete_instance(&mut self, id: Uuid) -> AppResult<bool> {
        self.delete_from("database_instances", id).await
    }

    async fn dependents(&mut self, instance: Uuid) -> AppResult<i64> {
        let (n,): (i64,) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM synced_tables WHERE instance_id = $1) \
             + (SELECT count(*) FROM change_feeds WHERE instance_id = $1)",
        )
        .bind(instance)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(n)
    }

    async fn instance_acl(&mut self, instance: Uuid) -> AppResult<Vec<(String, InstanceLevel)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT principal, level FROM database_instance_acl WHERE instance_id = $1 \
             ORDER BY principal, level",
        )
        .bind(instance)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(p, l)| Ok((p, InstanceLevel::parse(&l).map_err(corrupt)?)))
            .collect()
    }

    async fn instance_acl_add(
        &mut self,
        instance: Uuid,
        principal: &str,
        level: InstanceLevel,
        subject: &str,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO database_instance_acl (account_id, workspace_id, instance_id, principal, \
             level, subject) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(self.tenant.workspace_id)
        .bind(instance)
        .bind(principal)
        .bind(level.name())
        .bind(subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn instance_acl_remove(
        &mut self,
        instance: Uuid,
        principal: &str,
        level: InstanceLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "DELETE FROM database_instance_acl \
             WHERE instance_id = $1 AND principal = $2 AND level = $3 RETURNING subject",
        )
        .bind(instance)
        .bind(principal)
        .bind(level.name())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(subject,)| StoredSubject(subject)))
    }

    async fn insert_cleanup(&mut self, c: &OltpCleanup) -> AppResult<()> {
        cleanups::insert(&mut self.tx, self.tenant.account_id, c).await
    }

    async fn cleanup(&mut self, job: Uuid) -> AppResult<Option<OltpCleanup>> {
        cleanups::get(&mut self.tx, job).await
    }

    async fn insert_synced(&mut self, t: &SyncedTable) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO synced_tables (id, account_id, workspace_id, instance_id, source_table_id, \
             source_table, target_table, mode, snapshot_id, last_job_id, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(t.id)
        .bind(self.tenant.account_id)
        .bind(t.workspace_id)
        .bind(t.instance_id)
        .bind(t.source_table_id)
        .bind(&t.source_table)
        .bind(&t.target_table)
        .bind(t.mode.as_str())
        .bind(t.snapshot_id)
        .bind(t.last_job_id)
        .bind(&t.created_by)
        .bind(t.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn synced(&mut self, id: Uuid) -> AppResult<Option<SyncedTable>> {
        let sql = format!("SELECT {SYNCED_COLS} FROM synced_tables WHERE id = $1");
        let row: Option<SyncedRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(SyncedRow::into_domain).transpose()
    }

    async fn list_synced(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        n: usize,
    ) -> AppResult<Vec<SyncedTable>> {
        let sql = format!(
            "SELECT {SYNCED_COLS} FROM synced_tables WHERE instance_id = $1 \
             AND ($2::text IS NULL OR target_table COLLATE \"C\" > $2) \
             ORDER BY target_table COLLATE \"C\" LIMIT $3"
        );
        let rows: Vec<SyncedRow> = sqlx::query_as(&sql)
            .bind(instance)
            .bind(after)
            .bind(limit(n))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(SyncedRow::into_domain).collect()
    }

    async fn update_synced(&mut self, t: &SyncedTable) -> AppResult<()> {
        sqlx::query("UPDATE synced_tables SET snapshot_id = $2, last_job_id = $3 WHERE id = $1")
            .bind(t.id)
            .bind(t.snapshot_id)
            .bind(t.last_job_id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn delete_synced(&mut self, id: Uuid) -> AppResult<bool> {
        self.delete_from("synced_tables", id).await
    }

    async fn insert_online(
        &mut self,
        synced_table: Uuid,
        feature_table: Uuid,
        created_by: &str,
    ) -> AppResult<()> {
        super::online_tables::insert(self, (synced_table, feature_table), created_by).await
    }

    async fn online_tables(&mut self) -> AppResult<Vec<SyncedTable>> {
        super::online_tables::list(self, None).await
    }

    async fn online_table(&mut self, feature_table: Uuid) -> AppResult<Option<SyncedTable>> {
        Ok(super::online_tables::list(self, Some(feature_table))
            .await?
            .pop())
    }

    async fn insert_feed(&mut self, f: &ChangeFeed) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO change_feeds (id, account_id, workspace_id, instance_id, source_table, \
             target_table_id, target_table, last_job_id, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(f.id)
        .bind(self.tenant.account_id)
        .bind(f.workspace_id)
        .bind(f.instance_id)
        .bind(&f.source_table)
        .bind(f.target_table_id)
        .bind(&f.target_table)
        .bind(f.last_job_id)
        .bind(&f.created_by)
        .bind(f.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn feed(&mut self, id: Uuid) -> AppResult<Option<ChangeFeed>> {
        let sql = format!("SELECT {FEED_COLS} FROM change_feeds WHERE id = $1");
        let row: Option<FeedRow> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(Into::into))
    }

    async fn list_feeds(
        &mut self,
        instance: Uuid,
        after: Option<&str>,
        n: usize,
    ) -> AppResult<Vec<ChangeFeed>> {
        let sql = format!(
            "SELECT {FEED_COLS} FROM change_feeds WHERE instance_id = $1 \
             AND ($2::text IS NULL OR source_table COLLATE \"C\" > $2) \
             ORDER BY source_table COLLATE \"C\" LIMIT $3"
        );
        let rows: Vec<FeedRow> = sqlx::query_as(&sql)
            .bind(instance)
            .bind(after)
            .bind(limit(n))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn update_feed(&mut self, f: &ChangeFeed) -> AppResult<()> {
        sqlx::query("UPDATE change_feeds SET last_job_id = $2 WHERE id = $1")
            .bind(f.id)
            .bind(f.last_job_id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn delete_feed(&mut self, id: Uuid) -> AppResult<bool> {
        self.delete_from("change_feeds", id).await
    }
}
