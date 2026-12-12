//! Per-account billing records: credits and commitments, budgets, the
//! billing profile, alerts and the provider webhook events seen.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::billing_store::{PgBillingStore, corrupt};
use super::db_err;
use lake_billing::domain::alerts::{Alert, AlertKind, Severity};
use lake_billing::domain::budgets::{Budget, BudgetScope};
use lake_billing::domain::credits::{Commitment, CommitmentKind, Credit, CreditKind};
use lake_billing::domain::dunning::SuspendReason;
use lake_billing::domain::profile::BillingProfile;
use lake_billing::ports::{BillingProfileStore, BudgetStore, CreditStore};
use lake_kernel::application::AppResult;

const CREDIT_COLUMNS: &str = "SELECT id, account_id, kind, amount_micros, remaining_micros, \
     starts_at, expires_at, reason, granted_by, granted_at, commitment_id FROM platform.billing_credits";

#[derive(sqlx::FromRow)]
struct CreditRow {
    id: Uuid,
    account_id: Uuid,
    kind: String,
    amount_micros: i64,
    remaining_micros: i64,
    starts_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    reason: String,
    granted_by: String,
    granted_at: DateTime<Utc>,
    commitment_id: Option<Uuid>,
}

impl CreditRow {
    fn into_domain(self) -> AppResult<Credit> {
        Ok(Credit {
            id: self.id,
            account_id: self.account_id,
            kind: CreditKind::parse(&self.kind).map_err(|e| corrupt("credit kind", e))?,
            amount_micros: self.amount_micros,
            remaining_micros: self.remaining_micros,
            starts_at: self.starts_at,
            expires_at: self.expires_at,
            reason: self.reason,
            granted_by: self.granted_by,
            granted_at: self.granted_at,
            commitment_id: self.commitment_id,
        })
    }
}

/// Insert a credit inside a caller's transaction.
pub(super) async fn insert_credit(
    tx: &mut Transaction<'static, Postgres>,
    c: &Credit,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO platform.billing_credits (id, account_id, kind, amount_micros, remaining_micros, \
         starts_at, expires_at, reason, granted_by, granted_at, commitment_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(c.id)
    .bind(c.account_id)
    .bind(c.kind.as_str())
    .bind(c.amount_micros)
    .bind(c.remaining_micros)
    .bind(c.starts_at)
    .bind(c.expires_at)
    .bind(&c.reason)
    .bind(&c.granted_by)
    .bind(c.granted_at)
    .bind(c.commitment_id)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct CommitmentRow {
    id: Uuid,
    account_id: Uuid,
    kind: String,
    amount_micros: i64,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    created_by: String,
    created_at: DateTime<Utc>,
    settled_invoice_id: Option<Uuid>,
}

impl CommitmentRow {
    fn into_domain(self) -> AppResult<Commitment> {
        Ok(Commitment {
            id: self.id,
            account_id: self.account_id,
            kind: CommitmentKind::parse(&self.kind).map_err(|e| corrupt("commitment kind", e))?,
            amount_micros: self.amount_micros,
            starts_at: self.starts_at,
            ends_at: self.ends_at,
            created_by: self.created_by,
            created_at: self.created_at,
            settled_invoice_id: self.settled_invoice_id,
        })
    }
}

#[async_trait]
impl CreditStore for PgBillingStore {
    async fn credits(&self, account: Option<Uuid>) -> AppResult<Vec<Credit>> {
        let rows: Vec<CreditRow> = sqlx::query_as(&format!(
            "{CREDIT_COLUMNS} WHERE ($1::uuid IS NULL OR account_id = $1) ORDER BY granted_at DESC"
        ))
        .bind(account)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(CreditRow::into_domain).collect()
    }

    async fn insert_credit(&self, credit: &Credit) -> AppResult<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        insert_credit(&mut tx, credit).await?;
        tx.commit().await.map_err(db_err)
    }

    async fn commitments(&self, account: Option<Uuid>) -> AppResult<Vec<Commitment>> {
        let rows: Vec<CommitmentRow> = sqlx::query_as(
            "SELECT id, account_id, kind, amount_micros, starts_at, ends_at, created_by, created_at, \
             settled_invoice_id FROM platform.billing_commitments \
             WHERE ($1::uuid IS NULL OR account_id = $1) ORDER BY starts_at DESC",
        )
        .bind(account)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(CommitmentRow::into_domain).collect()
    }

    async fn insert_commitment(&self, c: &Commitment, credit: Option<&Credit>) -> AppResult<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO platform.billing_commitments (id, account_id, kind, amount_micros, \
             starts_at, ends_at, created_by, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(c.id)
        .bind(c.account_id)
        .bind(c.kind.as_str())
        .bind(c.amount_micros)
        .bind(c.starts_at)
        .bind(c.ends_at)
        .bind(&c.created_by)
        .bind(c.created_at)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        if let Some(credit) = credit {
            insert_credit(&mut tx, credit).await?;
        }
        tx.commit().await.map_err(db_err)
    }
}

const BUDGET_COLUMNS: &str = "SELECT id, account_id, name, scope_kind, scope_value, amount_micros, \
     thresholds, hard_cap, revision, capped_cycle, created_by, created_at, updated_at \
     FROM platform.billing_budgets";

#[derive(sqlx::FromRow)]
struct BudgetRow {
    id: Uuid,
    account_id: Uuid,
    name: String,
    scope_kind: String,
    scope_value: Option<String>,
    amount_micros: i64,
    thresholds: Vec<i32>,
    hard_cap: bool,
    revision: i32,
    capped_cycle: Option<DateTime<Utc>>,
    created_by: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl BudgetRow {
    fn into_domain(self) -> AppResult<Budget> {
        Ok(Budget {
            id: self.id,
            account_id: self.account_id,
            scope: BudgetScope::parse(&self.scope_kind, self.scope_value.as_deref())
                .map_err(|e| corrupt("budget scope", e))?,
            name: self.name,
            amount_micros: self.amount_micros,
            thresholds: self
                .thresholds
                .into_iter()
                .map(|t| u32::try_from(t).map_err(|e| corrupt("budget threshold", e)))
                .collect::<AppResult<_>>()?,
            hard_cap: self.hard_cap,
            revision: self.revision,
            capped_cycle: self.capped_cycle,
            created_by: self.created_by,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

#[async_trait]
impl BudgetStore for PgBillingStore {
    async fn budgets(&self, account: Option<Uuid>) -> AppResult<Vec<Budget>> {
        let rows: Vec<BudgetRow> = sqlx::query_as(&format!(
            "{BUDGET_COLUMNS} WHERE ($1::uuid IS NULL OR account_id = $1) ORDER BY name"
        ))
        .bind(account)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(BudgetRow::into_domain).collect()
    }

    async fn budget(&self, id: Uuid) -> AppResult<Option<Budget>> {
        let row: Option<BudgetRow> = sqlx::query_as(&format!("{BUDGET_COLUMNS} WHERE id = $1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        row.map(BudgetRow::into_domain).transpose()
    }

    async fn save_budget(&self, b: &Budget) -> AppResult<()> {
        let thresholds: Vec<i32> = b
            .thresholds
            .iter()
            .map(|t| i32::try_from(*t).unwrap_or(i32::MAX))
            .collect();
        sqlx::query(
            "INSERT INTO platform.billing_budgets (id, account_id, name, scope_kind, scope_value, \
             amount_micros, thresholds, hard_cap, revision, capped_cycle, created_by, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, scope_kind = excluded.scope_kind, \
             scope_value = excluded.scope_value, amount_micros = excluded.amount_micros, \
             thresholds = excluded.thresholds, hard_cap = excluded.hard_cap, \
             revision = excluded.revision, capped_cycle = excluded.capped_cycle, \
             updated_at = excluded.updated_at WHERE platform.billing_budgets.account_id = excluded.account_id",
        )
        .bind(b.id)
        .bind(b.account_id)
        .bind(&b.name)
        .bind(b.scope.kind())
        .bind(b.scope.value())
        .bind(b.amount_micros)
        .bind(thresholds)
        .bind(b.hard_cap)
        .bind(b.revision)
        .bind(b.capped_cycle)
        .bind(&b.created_by)
        .bind(b.created_at)
        .bind(b.updated_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_budget(&self, account: Uuid, id: Uuid) -> AppResult<bool> {
        let done =
            sqlx::query("DELETE FROM platform.billing_budgets WHERE account_id = $1 AND id = $2")
                .bind(account)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }
}

const PROFILE_COLUMNS: &str = "SELECT account_id, provider, customer_ref, payment_method, \
     payment_method_at, dunning_hold_until, dunning_hold_reason, suspended_for, updated_at \
     FROM platform.billing_profiles";

#[derive(sqlx::FromRow)]
struct ProfileRow {
    account_id: Uuid,
    provider: Option<String>,
    customer_ref: Option<String>,
    payment_method: Option<String>,
    payment_method_at: Option<DateTime<Utc>>,
    dunning_hold_until: Option<DateTime<Utc>>,
    dunning_hold_reason: Option<String>,
    suspended_for: Option<String>,
    updated_at: DateTime<Utc>,
}

impl ProfileRow {
    fn into_domain(self) -> AppResult<BillingProfile> {
        Ok(BillingProfile {
            account_id: self.account_id,
            provider: self.provider,
            customer_ref: self.customer_ref,
            payment_method: self.payment_method,
            payment_method_at: self.payment_method_at,
            dunning_hold_until: self.dunning_hold_until,
            dunning_hold_reason: self.dunning_hold_reason,
            suspended_for: self
                .suspended_for
                .as_deref()
                .map(SuspendReason::parse)
                .transpose()
                .map_err(|e| corrupt("suspension reason", e))?,
            updated_at: self.updated_at,
        })
    }
}

type AlertRow = (Uuid, Uuid, String, String, String, String, DateTime<Utc>);

fn alert_of(r: AlertRow) -> AppResult<Alert> {
    let (id, account_id, kind, severity, message, dedupe_key, created_at) = r;
    Ok(Alert {
        id,
        account_id,
        kind: AlertKind::parse(&kind).ok_or_else(|| corrupt("alert kind", &kind))?,
        severity: Severity::parse(&severity).ok_or_else(|| corrupt("alert severity", &severity))?,
        message,
        dedupe_key,
        created_at,
    })
}

#[async_trait]
impl BillingProfileStore for PgBillingStore {
    async fn profile(&self, account: Uuid) -> AppResult<Option<BillingProfile>> {
        let row: Option<ProfileRow> =
            sqlx::query_as(&format!("{PROFILE_COLUMNS} WHERE account_id = $1"))
                .bind(account)
                .fetch_optional(&self.pool)
                .await
                .map_err(db_err)?;
        row.map(ProfileRow::into_domain).transpose()
    }

    async fn profiles(&self) -> AppResult<Vec<BillingProfile>> {
        let rows: Vec<ProfileRow> = sqlx::query_as(PROFILE_COLUMNS)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        rows.into_iter().map(ProfileRow::into_domain).collect()
    }

    async fn save_profile(&self, p: &BillingProfile) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO platform.billing_profiles (account_id, provider, customer_ref, payment_method, \
             payment_method_at, dunning_hold_until, dunning_hold_reason, suspended_for, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT (account_id) DO UPDATE SET \
             provider = excluded.provider, customer_ref = excluded.customer_ref, \
             payment_method = excluded.payment_method, payment_method_at = excluded.payment_method_at, \
             dunning_hold_until = excluded.dunning_hold_until, \
             dunning_hold_reason = excluded.dunning_hold_reason, \
             suspended_for = excluded.suspended_for, updated_at = excluded.updated_at",
        )
        .bind(p.account_id)
        .bind(p.provider.as_deref())
        .bind(p.customer_ref.as_deref())
        .bind(p.payment_method.as_deref())
        .bind(p.payment_method_at)
        .bind(p.dunning_hold_until)
        .bind(p.dunning_hold_reason.as_deref())
        .bind(p.suspended_for.map(SuspendReason::as_str))
        .bind(p.updated_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn profile_by_customer(
        &self,
        provider: &str,
        customer_ref: &str,
    ) -> AppResult<Option<BillingProfile>> {
        let row: Option<ProfileRow> = sqlx::query_as(&format!(
            "{PROFILE_COLUMNS} WHERE provider = $1 AND customer_ref = $2"
        ))
        .bind(provider)
        .bind(customer_ref)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.map(ProfileRow::into_domain).transpose()
    }

    async fn insert_alert(&self, a: &Alert) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO platform.billing_alerts (id, account_id, kind, severity, message, dedupe_key, \
             created_at) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (dedupe_key) DO NOTHING",
        )
        .bind(a.id)
        .bind(a.account_id)
        .bind(a.kind.as_str())
        .bind(a.severity.as_str())
        .bind(&a.message)
        .bind(&a.dedupe_key)
        .bind(a.created_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }

    async fn alerts(&self, account: Option<Uuid>, limit: usize) -> AppResult<Vec<Alert>> {
        let rows: Vec<AlertRow> = sqlx::query_as(
            "SELECT id, account_id, kind, severity, message, dedupe_key, created_at \
             FROM platform.billing_alerts WHERE ($1::uuid IS NULL OR account_id = $1) \
             ORDER BY created_at DESC LIMIT $2",
        )
        .bind(account)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(alert_of).collect()
    }

    async fn record_webhook(
        &self,
        provider: &str,
        event_id: &str,
        kind: &str,
        at: DateTime<Utc>,
    ) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO platform.billing_webhook_events (provider, event_id, kind, received_at) \
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(provider)
        .bind(event_id)
        .bind(kind)
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() == 1)
    }
}
