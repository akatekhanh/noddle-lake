//! crates/billing's store over schema `platform` (migration 0032), as
//! lake_platform: price books and plans, and the usage ledger the rating
//! job reads (platform.usage_records). The other areas are in
//! billing_ledger, billing_invoices and billing_accounts.

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::db_err;
use lake_billing::domain::meters::Mode;
use lake_billing::domain::plans::{PlanAssignment, PlanKind};
use lake_billing::domain::price_book::{MonthlyFee, PriceEntry, PriceVersion};
use lake_billing::domain::rating::UsageLine;
use lake_billing::ports::{PriceBookStore, UsageFeed};
use lake_kernel::application::{AppError, AppResult};

/// The billing store (every crates/billing store trait).
pub struct PgBillingStore {
    /// lake_platform.
    pub(super) pool: PgPool,
}

impl PgBillingStore {
    pub fn new(platform: PgPool) -> Self {
        PgBillingStore { pool: platform }
    }
}

/// A stored value the domain refuses: the row is corrupt.
pub(super) fn corrupt(what: &str, e: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("stored {what} is not valid: {e}"))
}

fn entries_json(entries: &[PriceEntry]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|e| {
                json!({
                    "meter": e.meter,
                    "keys": e.keys,
                    "unit_price_micros": e.unit_price_micros,
                })
            })
            .collect(),
    )
}

fn entries_from(v: &Value) -> AppResult<Vec<PriceEntry>> {
    let mut out = Vec::new();
    for e in v.as_array().map_or(&[][..], Vec::as_slice) {
        let keys: BTreeMap<String, String> = e
            .get("keys")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        out.push(PriceEntry {
            meter: e
                .get("meter")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            keys,
            unit_price_micros: e
                .get("unit_price_micros")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        });
    }
    Ok(out)
}

fn fees_json(fees: &[MonthlyFee]) -> Value {
    Value::Array(
        fees.iter()
            .map(|f| json!({"code": f.code, "description": f.description, "amount_micros": f.amount_micros}))
            .collect(),
    )
}

fn fees_from(v: &Value) -> Vec<MonthlyFee> {
    let text = |f: &Value, k: &str| {
        f.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    v.as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|f| MonthlyFee {
            code: text(f, "code"),
            description: text(f, "description"),
            amount_micros: f.get("amount_micros").and_then(Value::as_i64).unwrap_or(0),
        })
        .collect()
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    id: Uuid,
    book: String,
    plan: String,
    mode: String,
    version: i32,
    effective_from: DateTime<Utc>,
    currency: String,
    entries: Value,
    monthly_fees: Value,
    note: String,
    created_by: String,
    created_at: DateTime<Utc>,
}

impl VersionRow {
    fn into_domain(self) -> AppResult<PriceVersion> {
        Ok(PriceVersion {
            id: self.id,
            plan: PlanKind::parse(&self.plan).map_err(|e| corrupt("plan", e))?,
            mode: Mode::parse(&self.mode).map_err(|e| corrupt("mode", e))?,
            entries: entries_from(&self.entries)?,
            monthly_fees: fees_from(&self.monthly_fees),
            book: self.book,
            version: self.version,
            effective_from: self.effective_from,
            currency: self.currency,
            note: self.note,
            created_by: self.created_by,
            created_at: self.created_at,
        })
    }
}

type PlanRow = (
    Uuid,
    Uuid,
    String,
    String,
    DateTime<Utc>,
    String,
    DateTime<Utc>,
);

fn plan_of(row: PlanRow) -> AppResult<PlanAssignment> {
    let (id, account_id, plan, book, effective_from, set_by, set_at) = row;
    Ok(PlanAssignment {
        id,
        account_id,
        plan: PlanKind::parse(&plan).map_err(|e| corrupt("plan", e))?,
        book,
        effective_from,
        set_by,
        set_at,
    })
}

#[async_trait]
impl PriceBookStore for PgBillingStore {
    async fn price_versions(&self) -> AppResult<Vec<PriceVersion>> {
        let rows: Vec<VersionRow> = sqlx::query_as(
            "SELECT id, book, plan, mode, version, effective_from, currency, entries, \
             monthly_fees, note, created_by, created_at FROM platform.billing_price_versions",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(VersionRow::into_domain).collect()
    }

    async fn insert_price_version(&self, v: &PriceVersion) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO platform.billing_price_versions (id, book, plan, mode, version, \
             effective_from, currency, entries, monthly_fees, note, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(v.id)
        .bind(&v.book)
        .bind(v.plan.as_str())
        .bind(v.mode.as_str())
        .bind(v.version)
        .bind(v.effective_from)
        .bind(&v.currency)
        .bind(entries_json(&v.entries))
        .bind(fees_json(&v.monthly_fees))
        .bind(&v.note)
        .bind(&v.created_by)
        .bind(v.created_at)
        .execute(&self.pool)
        .await
        .map_err(|e| match db_err(e) {
            AppError::AlreadyExists(_) => AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: price book {} ({}) has a version {} or one from that hour",
                v.book,
                v.mode.as_str(),
                v.version
            )),
            other => other,
        })?;
        Ok(())
    }

    async fn plan_history(&self, account: Option<Uuid>) -> AppResult<Vec<PlanAssignment>> {
        let rows: Vec<PlanRow> = sqlx::query_as(
            "SELECT id, account_id, plan, book, effective_from, set_by, set_at \
             FROM platform.billing_plans WHERE ($1::uuid IS NULL OR account_id = $1) \
             ORDER BY effective_from, set_at",
        )
        .bind(account)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(plan_of).collect()
    }

    async fn insert_plan(&self, p: &PlanAssignment) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO platform.billing_plans (id, account_id, plan, book, effective_from, set_by, set_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(p.id)
        .bind(p.account_id)
        .bind(p.plan.as_str())
        .bind(&p.book)
        .bind(p.effective_from)
        .bind(&p.set_by)
        .bind(p.set_at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct UsageRow {
    id: Uuid,
    seq: i64,
    usage_hour: DateTime<Utc>,
    account_id: Uuid,
    workspace_id: Option<Uuid>,
    meter: String,
    unit: String,
    quantity: f64,
    product: Option<String>,
    keys: Value,
    tags: Value,
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

impl From<UsageRow> for UsageLine {
    fn from(r: UsageRow) -> Self {
        UsageLine {
            record_id: r.id,
            seq: r.seq,
            usage_hour: r.usage_hour,
            account_id: r.account_id,
            workspace_id: r.workspace_id,
            meter: r.meter,
            unit: r.unit,
            quantity: r.quantity,
            product: r.product,
            keys: object(r.keys),
            tags: object(r.tags),
        }
    }
}

const USAGE_COLUMNS: &str = "SELECT id, seq, usage_hour, account_id, workspace_id, meter, unit, \
     quantity, product, keys, tags FROM platform.usage_records";

fn limit(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[async_trait]
impl UsageFeed for PgBillingStore {
    async fn usage_after(&self, after: i64, max: usize) -> AppResult<Vec<UsageLine>> {
        let rows: Vec<UsageRow> = sqlx::query_as(&format!(
            "{USAGE_COLUMNS} WHERE seq > $1 ORDER BY seq LIMIT $2"
        ))
        .bind(after)
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(UsageLine::from).collect())
    }

    async fn usage_between(
        &self,
        account: Option<Uuid>,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
        after: i64,
        max: usize,
    ) -> AppResult<Vec<UsageLine>> {
        let rows: Vec<UsageRow> = sqlx::query_as(&format!(
            "{USAGE_COLUMNS} WHERE usage_hour >= $1 AND usage_hour < $2 AND seq > $3 \
             AND ($4::uuid IS NULL OR account_id = $4) ORDER BY seq LIMIT $5"
        ))
        .bind(from)
        .bind(to)
        .bind(after)
        .bind(account)
        .bind(limit(max))
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(UsageLine::from).collect())
    }
}
