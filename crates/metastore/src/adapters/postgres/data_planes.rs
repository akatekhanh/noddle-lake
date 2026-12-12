//! DataPlaneStore over `data_planes` and `data_plane_agents` (migration
//! 0009, R-11). An account's own reads and writes run as lake_app under its
//! row-level scope; what spans accounts - admission of a connecting agent,
//! startup seeding, the relay's lookup - runs as lake_scheduler.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{db_err, tenant_tx};
use crate::domain::data_plane::PlaneUrls;
use crate::domain::{Admission, DataPlane, PlaneAgent, PlaneKind};
use crate::ports::DataPlaneStore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;

pub struct PgDataPlanes {
    app: PgPool,
    scheduler: PgPool,
}

impl PgDataPlanes {
    pub fn new(app: PgPool, scheduler: PgPool) -> Self {
        PgDataPlanes { app, scheduler }
    }

    async fn account_tx(&self, account: Uuid) -> AppResult<Transaction<'static, Postgres>> {
        tenant_tx(
            &self.app,
            Tenant {
                account_id: account,
                workspace_id: Uuid::nil(),
            },
        )
        .await
    }
}

type PlaneRow = (
    Uuid,
    Option<Uuid>,
    String,
    String,
    Option<String>,
    Option<String>,
);

const PLANE_COLS: &str = "id, account_id, name, kind, gateway_url, ai_gateway_url";
type AgentRow = (Uuid, String, DateTime<Utc>, Option<DateTime<Utc>>);

fn assemble(planes: Vec<PlaneRow>, agents: Vec<AgentRow>) -> AppResult<Vec<DataPlane>> {
    planes
        .into_iter()
        .map(
            |(id, account_id, name, kind, gateway_url, ai_gateway_url)| {
                Ok(DataPlane {
                    id,
                    account_id,
                    name,
                    kind: PlaneKind::parse(&kind)?,
                    urls: PlaneUrls {
                        gateway_url,
                        ai_gateway_url,
                    },
                    agents: agents
                        .iter()
                        .filter(|a| a.0 == id)
                        .map(|a| PlaneAgent {
                            identity: a.1.clone(),
                            added_at: a.2,
                            revoked_at: a.3,
                        })
                        .collect(),
                })
            },
        )
        .collect()
}

async fn agents_of(conn: &mut sqlx::PgConnection, planes: &[PlaneRow]) -> AppResult<Vec<AgentRow>> {
    let ids: Vec<Uuid> = planes.iter().map(|p| p.0).collect();
    sqlx::query_as(
        "SELECT data_plane_id, identity, added_at, revoked_at FROM data_plane_agents \
         WHERE data_plane_id = ANY($1) ORDER BY identity",
    )
    .bind(ids)
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

/// A unique violation on an agent identity or plane name.
fn taken(e: sqlx::Error, what: &str) -> AppError {
    match db_err(e) {
        AppError::AlreadyExists(_) => AppError::AlreadyExists(format!(
            "ALREADY_EXISTS: {what} is already registered (identities are unique on the platform, revoked ones included)"
        )),
        other => other,
    }
}

async fn insert_agent(
    tx: &mut Transaction<'static, Postgres>,
    plane: &DataPlane,
    identity: &str,
    by: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO data_plane_agents (identity, data_plane_id, account_id, added_by) VALUES ($1, $2, $3, $4)",
    )
    .bind(identity)
    .bind(plane.id)
    .bind(plane.account_id)
    .bind(by)
    .execute(&mut **tx)
    .await
    .map_err(|e| taken(e, &format!("agent identity {identity}")))?;
    Ok(())
}

#[async_trait]
impl DataPlaneStore for PgDataPlanes {
    async fn of_account(&self, account: Uuid) -> AppResult<Vec<DataPlane>> {
        let mut tx = self.account_tx(account).await?;
        let planes: Vec<PlaneRow> = sqlx::query_as(&format!(
            "SELECT {PLANE_COLS} FROM data_planes WHERE account_id = $1 ORDER BY name"
        ))
        .bind(account)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
        let agents = agents_of(&mut tx, &planes).await?;
        assemble(planes, agents)
    }

    async fn get(&self, id: Uuid) -> AppResult<Option<DataPlane>> {
        let mut conn = self.scheduler.acquire().await.map_err(db_err)?;
        let planes: Vec<PlaneRow> = sqlx::query_as(&format!(
            "SELECT {PLANE_COLS} FROM data_planes WHERE id = $1"
        ))
        .bind(id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let agents = agents_of(&mut conn, &planes).await?;
        Ok(assemble(planes, agents)?.into_iter().next())
    }

    async fn register(&self, plane: &DataPlane, by: &str) -> AppResult<()> {
        let account = plane
            .account_id
            .ok_or_else(|| AppError::invalid("only customer planes are registered"))?;
        let mut tx = self.account_tx(account).await?;
        sqlx::query(
            "INSERT INTO data_planes (id, account_id, name, kind, created_by, gateway_url, ai_gateway_url) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(plane.id)
        .bind(account)
        .bind(&plane.name)
        .bind(plane.kind.as_str())
        .bind(by)
        .bind(&plane.urls.gateway_url)
        .bind(&plane.urls.ai_gateway_url)
        .execute(&mut *tx)
        .await
        .map_err(|e| taken(e, &format!("data plane name {}", plane.name)))?;
        for a in &plane.agents {
            insert_agent(&mut tx, plane, &a.identity, by).await?;
        }
        tx.commit().await.map_err(db_err)
    }

    async fn change_agents(
        &self,
        plane: &DataPlane,
        add: &[String],
        revoke: &[String],
        (by, at): (&str, DateTime<Utc>),
    ) -> AppResult<()> {
        let account = plane
            .account_id
            .ok_or_else(|| AppError::invalid("the managed plane is changed by configuration"))?;
        let mut tx = self.account_tx(account).await?;
        for identity in add {
            insert_agent(&mut tx, plane, identity, by).await?;
        }
        sqlx::query(
            "UPDATE data_plane_agents SET revoked_at = $3, revoked_by = $4 \
             WHERE data_plane_id = $1 AND identity = ANY($2) AND revoked_at IS NULL",
        )
        .bind(plane.id)
        .bind(revoke)
        .bind(at)
        .bind(by)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)
    }

    async fn seed(&self, plane: &DataPlane, by: &str) -> AppResult<Vec<String>> {
        let mut tx = self.scheduler.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO data_planes (id, account_id, name, kind, created_by) VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(plane.id)
        .bind(plane.account_id)
        .bind(&plane.name)
        .bind(plane.kind.as_str())
        .bind(by)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        let mut skipped = Vec::new();
        for a in &plane.agents {
            let owner: Option<(Uuid,)> = sqlx::query_as(
                "INSERT INTO data_plane_agents (identity, data_plane_id, account_id, added_by) \
                 VALUES ($1, $2, $3, $4) ON CONFLICT (identity) DO UPDATE SET identity = EXCLUDED.identity \
                 RETURNING data_plane_id",
            )
            .bind(&a.identity)
            .bind(plane.id)
            .bind(plane.account_id)
            .bind(by)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
            if owner.is_some_and(|(p,)| p != plane.id) {
                skipped.push(a.identity.clone());
            }
        }
        tx.commit().await.map_err(db_err)?;
        Ok(skipped)
    }

    async fn admission(&self, identity: &str) -> AppResult<Option<Admission>> {
        let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT data_plane_id, account_id FROM data_plane_agents WHERE identity = $1 AND revoked_at IS NULL",
        )
        .bind(identity)
        .fetch_optional(&self.scheduler)
        .await
        .map_err(db_err)?;
        Ok(row.map(|(data_plane_id, account_id)| Admission {
            data_plane_id,
            account_id,
        }))
    }

    async fn assign_unplaced(&self, account: Uuid, plane: Uuid) -> AppResult<u64> {
        let done = sqlx::query(
            "UPDATE workspaces SET data_plane_id = $2 WHERE account_id = $1 AND data_plane_id IS NULL",
        )
        .bind(account)
        .bind(plane)
        .execute(&self.scheduler)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected())
    }

    async fn agents_for_workspace(&self, account: Uuid, workspace: Uuid) -> AppResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "WITH ws AS (SELECT data_plane_id FROM workspaces WHERE id = $2 AND account_id = $1) \
             SELECT identity FROM data_plane_agents WHERE revoked_at IS NULL AND ( \
               data_plane_id = (SELECT data_plane_id FROM ws) \
               OR ((SELECT data_plane_id FROM ws) IS NULL AND account_id = $1)) ORDER BY identity",
        )
        .bind(account)
        .bind(workspace)
        .fetch_all(&self.scheduler)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(i,)| i).collect())
    }
}
