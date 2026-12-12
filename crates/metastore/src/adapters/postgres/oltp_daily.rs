//! OltpDailyRepository (migration 0012): instance state and settings and
//! backups of the calling workspace (RLS); and PgOltpFleet, the scheduler's
//! cross-tenant view of instances due a backup (role lake_scheduler).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::oltp_daily::{BackupKind, DatabaseBackup};
use crate::domain::{DatabaseInstance, InstanceState, JobStatus};
use crate::ports::{DueBackup, ExpiredBackup, OltpDailyRepository, OltpFleet};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

#[derive(sqlx::FromRow)]
struct BackupRow {
    id: Uuid,
    workspace_id: Uuid,
    instance_id: Uuid,
    kind: String,
    created_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    status: String,
    size_bytes: Option<i64>,
}

impl BackupRow {
    fn into_domain(self) -> AppResult<DatabaseBackup> {
        let corrupt = |e| AppError::internal(format!("stored backup row is invalid: {e}"));
        Ok(DatabaseBackup {
            id: self.id,
            workspace_id: self.workspace_id,
            instance_id: self.instance_id,
            kind: BackupKind::parse(&self.kind).map_err(corrupt)?,
            created_at: self.created_at,
            expires_at: self.expires_at,
            job_status: JobStatus::parse(&self.status).map_err(corrupt)?,
            size_bytes: self.size_bytes,
        })
    }
}

const BACKUP_SELECT: &str = "SELECT b.id, b.workspace_id, b.instance_id, b.kind, b.created_at, \
     b.expires_at, j.status, (j.result ->> 'size_bytes')::bigint AS size_bytes \
     FROM database_backups b JOIN jobs j ON j.id = b.id";

#[async_trait]
impl OltpDailyRepository for PgUnitOfWork {
    async fn save_instance(&mut self, i: &DatabaseInstance) -> AppResult<()> {
        sqlx::query(
            "UPDATE database_instances SET state = $2, last_job_id = $3, capacity = $4, \
             backup_retention_days = $5 WHERE id = $1",
        )
        .bind(i.id)
        .bind(i.state.as_str())
        .bind(i.last_job_id)
        .bind(&i.capacity)
        .bind(i.backup_retention_days)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn set_state(
        &mut self,
        id: Uuid,
        from: InstanceState,
        to: InstanceState,
    ) -> AppResult<bool> {
        let done =
            sqlx::query("UPDATE database_instances SET state = $3 WHERE id = $1 AND state = $2")
                .bind(id)
                .bind(from.as_str())
                .bind(to.as_str())
                .execute(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn insert_backup(&mut self, b: &DatabaseBackup) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO database_backups (id, account_id, workspace_id, instance_id, kind, \
             created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(b.id)
        .bind(self.tenant.account_id)
        .bind(b.workspace_id)
        .bind(b.instance_id)
        .bind(b.kind.as_str())
        .bind(b.created_at)
        .bind(b.expires_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn list_backups(
        &mut self,
        instance: Uuid,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<DatabaseBackup>> {
        let sql = format!(
            "{BACKUP_SELECT} WHERE b.instance_id = $1 AND (b.expires_at IS NULL OR b.expires_at > $2) \
             ORDER BY b.created_at DESC, b.id DESC LIMIT $3"
        );
        let rows: Vec<BackupRow> = sqlx::query_as(&sql)
            .bind(instance)
            .bind(now)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(BackupRow::into_domain).collect()
    }

    async fn backup_of_job(&mut self, job: Uuid) -> AppResult<Option<DatabaseBackup>> {
        let sql = format!("{BACKUP_SELECT} WHERE b.id = $1");
        let row: Option<BackupRow> = sqlx::query_as(&sql)
            .bind(job)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        row.map(BackupRow::into_domain).transpose()
    }

    async fn set_backup_deletion(&mut self, backup: Uuid, job: Uuid) -> AppResult<()> {
        sqlx::query("UPDATE database_backups SET delete_job_id = $2 WHERE id = $1")
            .bind(backup)
            .bind(job)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn forget_backup(&mut self, backup: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM database_backups WHERE id = $1")
            .bind(backup)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }
}

pub struct PgOltpFleet {
    pool: PgPool,
}

impl PgOltpFleet {
    /// `pool` must run as lake_scheduler (see `connect_scheduler`).
    pub fn new(pool: PgPool) -> Self {
        PgOltpFleet { pool }
    }
}

#[async_trait]
impl OltpFleet for PgOltpFleet {
    async fn due_backups(&self, before: DateTime<Utc>, limit: usize) -> AppResult<Vec<DueBackup>> {
        let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
            "SELECT i.account_id, i.workspace_id, i.id FROM database_instances i \
             WHERE i.state = 'AVAILABLE' AND NOT EXISTS (SELECT 1 FROM database_backups b \
               WHERE b.instance_id = i.id AND b.kind = 'scheduled' AND b.created_at >= $1) \
             ORDER BY i.created_at LIMIT $2",
        )
        .bind(before)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(account_id, workspace_id, instance_id)| DueBackup {
                tenant: Tenant {
                    account_id,
                    workspace_id,
                },
                instance_id,
            })
            .collect())
    }

    async fn expired_backups(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> AppResult<Vec<ExpiredBackup>> {
        let rows: Vec<(Uuid, Uuid, Uuid, Uuid, String, Option<String>)> = sqlx::query_as(
            "SELECT b.account_id, b.workspace_id, b.id, b.instance_id, j.status, d.status \
             FROM database_backups b JOIN jobs j ON j.id = b.id \
             LEFT JOIN jobs d ON d.id = b.delete_job_id \
             WHERE b.expires_at < $1 AND (d.id IS NULL OR d.status NOT IN ('pending', 'running')) \
             ORDER BY b.expires_at LIMIT $2",
        )
        .bind(now)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter()
            .map(|(account_id, workspace_id, backup_id, instance_id, b, d)| {
                Ok(ExpiredBackup {
                    tenant: Tenant {
                        account_id,
                        workspace_id,
                    },
                    backup_id,
                    instance_id,
                    backup_status: JobStatus::parse(&b)?,
                    deletion_status: d.as_deref().map(JobStatus::parse).transpose()?,
                })
            })
            .collect()
    }
}
