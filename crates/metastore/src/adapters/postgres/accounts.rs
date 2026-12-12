//! AccountStore over the `accounts` registry (migration 0009). The registry
//! is not row-level scoped: lake_app writes it, and reads that span accounts
//! (listings, workspace counts) run as lake_scheduler, the one role that
//! sees every tenant's workspaces.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use crate::domain::tenancy::{Engine, Product, Quotas};
use crate::domain::{Account, AccountStatus, DeploymentMode, DeploymentState};
use crate::ports::{AccountRow, AccountStore, HealthReport};
use lake_kernel::application::{AppError, AppResult};

pub struct PgAccounts {
    /// lake_app: inserts and updates.
    app: PgPool,
    /// lake_scheduler: reads across accounts.
    scheduler: PgPool,
}

impl PgAccounts {
    pub fn new(app: PgPool, scheduler: PgPool) -> Self {
        PgAccounts { app, scheduler }
    }
}

const COLS: &str = "a.id, a.name, a.display_name, a.status, a.suspended_at, a.deployment_mode, a.region, \
     a.first_admin, a.max_workspaces, a.workspace_creations_per_day, a.max_running_workers, a.products, a.engines, a.fga_store, \
     a.default_workspace_id, a.created_at, a.release_channel, a.deployment_version, \
     a.deployment_last_seen_at, a.reported_workspace_count";

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    display_name: Option<String>,
    status: String,
    suspended_at: Option<DateTime<Utc>>,
    deployment_mode: String,
    region: Option<String>,
    first_admin: Option<String>,
    max_workspaces: i32,
    workspace_creations_per_day: i32,
    max_running_workers: i32,
    products: Vec<String>,
    engines: Vec<String>,
    fga_store: Option<String>,
    default_workspace_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    release_channel: Option<String>,
    deployment_version: Option<String>,
    deployment_last_seen_at: Option<DateTime<Utc>>,
    reported_workspace_count: Option<i32>,
}

impl TryFrom<Row> for Account {
    type Error = AppError;

    fn try_from(r: Row) -> AppResult<Self> {
        let mode = DeploymentMode::parse(&r.deployment_mode)?;
        let deployment = (mode == DeploymentMode::Byoc).then(|| DeploymentState {
            release_channel: r.release_channel.unwrap_or_else(|| "stable".into()),
            version: r.deployment_version,
            last_seen_at: r.deployment_last_seen_at,
            workspace_count: r.reported_workspace_count.map(i64::from),
        });
        Ok(Account {
            id: r.id,
            name: r.name,
            display_name: r.display_name,
            status: AccountStatus::parse(&r.status)?,
            suspended_at: r.suspended_at,
            mode,
            region: r.region,
            first_admin: r.first_admin,
            quotas: Quotas {
                max_workspaces: r.max_workspaces,
                workspace_creations_per_day: r.workspace_creations_per_day,
                max_running_workers: r.max_running_workers,
            },
            products: r
                .products
                .iter()
                .map(|p| Product::parse(p))
                .collect::<Result<_, _>>()?,
            engines: r
                .engines
                .iter()
                .map(|e| Engine::parse(e))
                .collect::<Result<_, _>>()?,
            fga_store: r.fga_store,
            default_workspace_id: r.default_workspace_id,
            created_at: r.created_at,
            deployment,
        })
    }
}

fn names<T: Copy>(items: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
    items.iter().map(|i| name(*i)).collect()
}

#[async_trait]
impl AccountStore for PgAccounts {
    async fn get(&self, id: Uuid) -> AppResult<Option<Account>> {
        let sql = format!("SELECT {COLS} FROM accounts a WHERE a.id = $1");
        let row: Option<Row> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&self.app)
            .await
            .map_err(db_err)?;
        row.map(Account::try_from).transpose()
    }

    async fn by_name(&self, name: &str) -> AppResult<Option<Account>> {
        let sql = format!("SELECT {COLS} FROM accounts a WHERE a.name = $1");
        let row: Option<Row> = sqlx::query_as(&sql)
            .bind(name)
            .fetch_optional(&self.app)
            .await
            .map_err(db_err)?;
        row.map(Account::try_from).transpose()
    }

    async fn list(
        &self,
        status: Option<AccountStatus>,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<AccountRow>> {
        let sql = format!(
            "SELECT {COLS}, (SELECT count(*) FROM workspaces w WHERE w.account_id = a.id) AS live_count \
             FROM accounts a WHERE ($1::text IS NULL OR a.status = $1) \
             AND ($2::text IS NULL OR a.name COLLATE \"C\" > $2) ORDER BY a.name COLLATE \"C\" LIMIT $3"
        );
        let rows = sqlx::query(&sql)
            .bind(status.map(AccountStatus::as_str))
            .bind(after)
            .bind(i64::try_from(limit).unwrap_or(i64::MAX))
            .fetch_all(&self.scheduler)
            .await
            .map_err(db_err)?;
        rows.into_iter()
            .map(|r| {
                use sqlx::{FromRow, Row as _};
                let live: i64 = r.try_get("live_count").map_err(db_err)?;
                let account = Account::try_from(Row::from_row(&r).map_err(db_err)?)?;
                let workspace_count = match &account.deployment {
                    Some(d) => d.workspace_count.unwrap_or(0),
                    None => live,
                };
                Ok(AccountRow {
                    account,
                    workspace_count,
                })
            })
            .collect()
    }

    async fn usage(&self, account: Uuid, since: DateTime<Utc>) -> AppResult<(i64, i64)> {
        sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE created_at > $2) FROM workspaces WHERE account_id = $1",
        )
        .bind(account)
        .bind(since)
        .fetch_one(&self.scheduler)
        .await
        .map_err(db_err)
    }

    async fn insert(&self, a: &Account, token_hash: Option<&str>) -> AppResult<()> {
        let taken: Option<(Uuid,)> =
            sqlx::query_as("SELECT id FROM accounts WHERE name = $1 OR id = $2")
                .bind(&a.name)
                .bind(a.id)
                .fetch_optional(&self.app)
                .await
                .map_err(db_err)?;
        if taken.is_some() {
            return Err(AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: an account named {} exists (names are never reused)",
                a.name
            )));
        }
        sqlx::query(
            "INSERT INTO accounts (id, name, display_name, status, suspended_at, deployment_mode, region, \
             first_admin, max_workspaces, workspace_creations_per_day, products, engines, fga_store, \
             default_workspace_id, created_at, deployment_token_hash, release_channel, max_running_workers) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)",
        )
        .bind(a.id)
        .bind(&a.name)
        .bind(&a.display_name)
        .bind(a.status.as_str())
        .bind(a.suspended_at)
        .bind(a.mode.as_str())
        .bind(&a.region)
        .bind(&a.first_admin)
        .bind(a.quotas.max_workspaces)
        .bind(a.quotas.workspace_creations_per_day)
        .bind(names(&a.products, Product::as_str))
        .bind(names(&a.engines, Engine::as_str))
        .bind(&a.fga_store)
        .bind(a.default_workspace_id)
        .bind(a.created_at)
        .bind(token_hash)
        .bind(a.deployment.as_ref().map(|d| d.release_channel.clone()))
        .bind(a.quotas.max_running_workers)
        .execute(&self.app)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn ensure(&self, a: &Account) -> AppResult<Account> {
        if let Some(found) = self.get(a.id).await? {
            if found.name != a.name {
                return Err(AppError::invalid(format!(
                    "account {} is named {}, not {}",
                    a.id, found.name, a.name
                )));
            }
            return Ok(found);
        }
        // The row of a pre-phase-5 metastore keeps its id; insert races
        // with another process starting on the same database are harmless.
        match self.insert(a, None).await {
            Ok(()) | Err(AppError::AlreadyExists(_)) => {}
            Err(e) => return Err(e),
        }
        self.get(a.id)
            .await?
            .ok_or_else(|| AppError::invalid(format!("account name {} is taken", a.name)))
    }

    async fn update(&self, a: &Account) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET display_name = $2, status = $3, suspended_at = $4, deployment_mode = $5, \
             region = $6, first_admin = $7, max_workspaces = $8, workspace_creations_per_day = $9, \
             products = $10, engines = $11, fga_store = $12, default_workspace_id = $13, max_running_workers = $14, \
             updated_at = now() WHERE id = $1",
        )
        .bind(a.id)
        .bind(&a.display_name)
        .bind(a.status.as_str())
        .bind(a.suspended_at)
        .bind(a.mode.as_str())
        .bind(&a.region)
        .bind(&a.first_admin)
        .bind(a.quotas.max_workspaces)
        .bind(a.quotas.workspace_creations_per_day)
        .bind(names(&a.products, Product::as_str))
        .bind(names(&a.engines, Engine::as_str))
        .bind(&a.fga_store)
        .bind(a.default_workspace_id)
        .bind(a.quotas.max_running_workers)
        .execute(&self.app)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn token_hash(&self, account: Uuid) -> AppResult<Option<String>> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT deployment_token_hash FROM accounts WHERE id = $1")
                .bind(account)
                .fetch_optional(&self.app)
                .await
                .map_err(db_err)?;
        Ok(row.and_then(|(h,)| h))
    }

    async fn record_deployment(
        &self,
        account: Uuid,
        at: DateTime<Utc>,
        report: Option<&HealthReport>,
    ) -> AppResult<()> {
        let Some(r) = report else {
            sqlx::query("UPDATE accounts SET deployment_last_seen_at = $2 WHERE id = $1")
                .bind(account)
                .bind(at)
                .execute(&self.app)
                .await
                .map_err(db_err)?;
            return Ok(());
        };
        let usage = json!({
            "healthy": r.healthy,
            "connected_agents": r.connected_agents,
            "meters": r.usage,
        });
        sqlx::query(
            "UPDATE accounts SET deployment_last_seen_at = $2, deployment_version = $3, \
             reported_workspace_count = coalesce($4, reported_workspace_count), reported_usage = $5 WHERE id = $1",
        )
        .bind(account)
        .bind(at)
        .bind(&r.version)
        .bind(r.workspace_count.and_then(|c| i32::try_from(c).ok()))
        .bind(usage)
        .execute(&self.app)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
