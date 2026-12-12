//! FleetRecords (migration 0026): every data plane with its agents (read as
//! lake_scheduler, the one role that sees every account's planes), agent
//! status snapshots, releases, each account's ring and window, and
//! feature flags (schema `platform`, as lake_platform).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::domain::PlaneAgent;
use crate::domain::platform_ops::fleet::{
    AccountRing, AgentStatus, FeatureFlag, FleetSettings, MaintenanceWindow, Release, ReleaseRing,
    ReleaseTrack,
};
use crate::ports::platform_ops::{FleetPlane, FleetRecords};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::DomainError;

pub struct PgFleetRecords {
    /// lake_platform: schema `platform` (see `connect_platform`).
    platform: PgPool,
    /// lake_scheduler: data planes across accounts.
    scheduler: PgPool,
}

impl PgFleetRecords {
    pub fn new(platform: PgPool, scheduler: PgPool) -> Self {
        PgFleetRecords {
            platform,
            scheduler,
        }
    }
}

fn corrupt(e: DomainError) -> AppError {
    AppError::internal(format!("stored fleet record is invalid: {e}"))
}

#[derive(sqlx::FromRow)]
struct ReleaseRow {
    id: Uuid,
    version: String,
    channel: String,
    ring: String,
    notes: String,
    created_by: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<ReleaseRow> for Release {
    type Error = AppError;
    fn try_from(r: ReleaseRow) -> AppResult<Self> {
        Ok(Release {
            id: r.id,
            version: r.version,
            channel: ReleaseTrack::parse(&r.channel).map_err(corrupt)?,
            ring: ReleaseRing::parse(&r.ring).map_err(corrupt)?,
            notes: r.notes,
            created_by: r.created_by,
            created_at: r.created_at,
            updated_at: r.updated_at,
        })
    }
}

const RELEASE_COLS: &str = "id, version, channel, ring, notes, created_by, created_at, updated_at";

#[derive(sqlx::FromRow)]
struct SettingsRow {
    account_id: Uuid,
    release_channel: String,
    ring: String,
    window_day: Option<i16>,
    window_start_hour: i16,
    window_hours: i16,
    updated_by: String,
    updated_at: DateTime<Utc>,
}

fn small(v: i16) -> u8 {
    u8::try_from(v).unwrap_or(0)
}

impl TryFrom<SettingsRow> for FleetSettings {
    type Error = AppError;
    fn try_from(r: SettingsRow) -> AppResult<Self> {
        Ok(FleetSettings {
            account_id: r.account_id,
            channel: ReleaseTrack::parse(&r.release_channel).map_err(corrupt)?,
            ring: AccountRing::parse(&r.ring).map_err(corrupt)?,
            window: MaintenanceWindow {
                day: r.window_day.map(small),
                start_hour: small(r.window_start_hour),
                hours: small(r.window_hours),
            },
            updated_by: r.updated_by,
            updated_at: r.updated_at,
        })
    }
}

#[async_trait]
impl FleetRecords for PgFleetRecords {
    async fn planes(&self) -> AppResult<Vec<FleetPlane>> {
        let planes: Vec<(Uuid, Option<Uuid>, String, String)> = sqlx::query_as(
            "SELECT id, account_id, name, kind FROM data_planes \
             ORDER BY account_id IS NOT NULL, name, id",
        )
        .fetch_all(&self.scheduler)
        .await
        .map_err(db_err)?;
        let agents: Vec<(String, Uuid, DateTime<Utc>, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT identity, data_plane_id, added_at, revoked_at FROM data_plane_agents \
             ORDER BY identity",
        )
        .fetch_all(&self.scheduler)
        .await
        .map_err(db_err)?;
        Ok(planes
            .into_iter()
            .map(|(id, account_id, name, kind)| FleetPlane {
                id,
                account_id,
                name,
                kind,
                agents: agents
                    .iter()
                    .filter(|a| a.1 == id)
                    .map(|(identity, _, added_at, revoked_at)| PlaneAgent {
                        identity: identity.clone(),
                        added_at: *added_at,
                        revoked_at: *revoked_at,
                    })
                    .collect(),
            })
            .collect())
    }

    async fn agent_statuses(&self) -> AppResult<Vec<AgentStatus>> {
        type Row = (
            String,
            String,
            Vec<String>,
            Option<DateTime<Utc>>,
            DateTime<Utc>,
            i32,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT identity, version, capabilities, connected_at, last_seen_at, running_jobs \
             FROM platform.fleet_agents ORDER BY identity",
        )
        .fetch_all(&self.platform)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| AgentStatus {
                identity: r.0,
                version: r.1,
                capabilities: r.2,
                connected_at: r.3,
                last_seen_at: r.4,
                running_jobs: r.5,
            })
            .collect())
    }

    async fn save_agent_statuses(&self, statuses: &[AgentStatus]) -> AppResult<()> {
        for s in statuses {
            sqlx::query(
                "INSERT INTO platform.fleet_agents AS f (identity, version, capabilities, connected_at, last_seen_at, running_jobs) \
                 VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (identity) DO UPDATE SET \
                 version = excluded.version, capabilities = excluded.capabilities, \
                 connected_at = excluded.connected_at, running_jobs = excluded.running_jobs, \
                 last_seen_at = greatest(f.last_seen_at, excluded.last_seen_at)",
            )
            .bind(&s.identity)
            .bind(&s.version)
            .bind(&s.capabilities)
            .bind(s.connected_at)
            .bind(s.last_seen_at)
            .bind(s.running_jobs)
            .execute(&self.platform)
            .await
            .map_err(db_err)?;
        }
        Ok(())
    }

    async fn releases(&self) -> AppResult<Vec<Release>> {
        let rows: Vec<ReleaseRow> = sqlx::query_as(&format!(
            "SELECT {RELEASE_COLS} FROM platform.releases ORDER BY created_at DESC, id LIMIT 200"
        ))
        .fetch_all(&self.platform)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(Release::try_from).collect()
    }

    async fn release(&self, id: Uuid) -> AppResult<Option<Release>> {
        let row: Option<ReleaseRow> = sqlx::query_as(&format!(
            "SELECT {RELEASE_COLS} FROM platform.releases WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.platform)
        .await
        .map_err(db_err)?;
        row.map(Release::try_from).transpose()
    }

    async fn insert_release(&self, r: &Release) -> AppResult<()> {
        sqlx::query(&format!(
            "INSERT INTO platform.releases ({RELEASE_COLS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
        ))
        .bind(r.id)
        .bind(&r.version)
        .bind(r.channel.as_str())
        .bind(r.ring.as_str())
        .bind(&r.notes)
        .bind(&r.created_by)
        .bind(r.created_at)
        .bind(r.updated_at)
        .execute(&self.platform)
        .await
        .map_err(|e| match db_err(e) {
            AppError::AlreadyExists(_) => AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: release {} exists on the {} channel",
                r.version,
                r.channel.as_str()
            )),
            other => other,
        })?;
        Ok(())
    }

    async fn save_release(&self, r: &Release) -> AppResult<()> {
        sqlx::query(
            "UPDATE platform.releases SET ring = $2, notes = $3, updated_at = $4 WHERE id = $1",
        )
        .bind(r.id)
        .bind(r.ring.as_str())
        .bind(&r.notes)
        .bind(r.updated_at)
        .execute(&self.platform)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn fleet_settings(&self) -> AppResult<Vec<FleetSettings>> {
        let rows: Vec<SettingsRow> = sqlx::query_as(
            "SELECT account_id, release_channel, ring, window_day, window_start_hour, window_hours, \
             updated_by, updated_at FROM platform.account_fleet_settings",
        )
        .fetch_all(&self.platform)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(FleetSettings::try_from).collect()
    }

    async fn save_fleet_settings(&self, s: &FleetSettings) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO platform.account_fleet_settings (account_id, release_channel, ring, window_day, \
             window_start_hour, window_hours, updated_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (account_id) DO UPDATE SET \
             release_channel = excluded.release_channel, ring = excluded.ring, \
             window_day = excluded.window_day, window_start_hour = excluded.window_start_hour, \
             window_hours = excluded.window_hours, updated_by = excluded.updated_by, \
             updated_at = excluded.updated_at",
        )
        .bind(s.account_id)
        .bind(s.channel.as_str())
        .bind(s.ring.as_str())
        .bind(s.window.day.map(i16::from))
        .bind(i16::from(s.window.start_hour))
        .bind(i16::from(s.window.hours))
        .bind(&s.updated_by)
        .bind(s.updated_at)
        .execute(&self.platform)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn flags(&self, account: Option<Uuid>) -> AppResult<Vec<FeatureFlag>> {
        let rows: Vec<(Uuid, String, bool, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT account_id, flag, enabled, updated_by, updated_at FROM platform.feature_flags \
             WHERE ($1::uuid IS NULL OR account_id = $1) ORDER BY account_id, flag",
        )
        .bind(account)
        .fetch_all(&self.platform)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(
                |(account_id, flag, enabled, updated_by, updated_at)| FeatureFlag {
                    account_id,
                    flag,
                    enabled,
                    updated_by,
                    updated_at,
                },
            )
            .collect())
    }

    async fn save_flag(&self, f: &FeatureFlag) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO platform.feature_flags (account_id, flag, enabled, updated_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (account_id, flag) DO UPDATE SET \
             enabled = excluded.enabled, updated_by = excluded.updated_by, updated_at = excluded.updated_at",
        )
        .bind(f.account_id)
        .bind(&f.flag)
        .bind(f.enabled)
        .bind(&f.updated_by)
        .bind(f.updated_at)
        .execute(&self.platform)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
