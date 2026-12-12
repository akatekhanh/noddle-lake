//! Rated usage (platform.billing_rated_usage) and the rating cursor: one
//! line per usage record, inserted once by the rating job, rewritten by a
//! re-rating only while no invoice has taken it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::billing_store::{PgBillingStore, corrupt};
use super::db_err;
use lake_billing::domain::budgets::BudgetScope;
use lake_billing::domain::plans::PlanKind;
use lake_billing::domain::rating::{RateStatus, RatedLine};
use lake_billing::ports::{RatedFilter, RatedGroup, RatedLedger, RatedRow};
use lake_kernel::application::AppResult;

const CURSOR: &str = "rating";

const INSERT: &str = "INSERT INTO platform.billing_rated_usage (usage_record_id, account_id, \
     workspace_id, usage_hour, meter, unit, product, quantity, plan, book, price_version_id, \
     unit_price_micros, amount_micros, currency, status, tags, rated_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)";

const RERATE: &str = " ON CONFLICT (usage_record_id) DO UPDATE SET plan = excluded.plan, \
     book = excluded.book, price_version_id = excluded.price_version_id, \
     unit_price_micros = excluded.unit_price_micros, amount_micros = excluded.amount_micros, \
     currency = excluded.currency, status = excluded.status, rated_at = excluded.rated_at \
     WHERE platform.billing_rated_usage.invoice_id IS NULL";

async fn insert(
    tx: &mut Transaction<'static, Postgres>,
    sql: &str,
    l: &RatedLine,
) -> AppResult<u64> {
    let done = sqlx::query(sql)
        .bind(l.usage_record_id)
        .bind(l.account_id)
        .bind(l.workspace_id)
        .bind(l.usage_hour)
        .bind(&l.meter)
        .bind(&l.unit)
        .bind(l.product.as_deref())
        .bind(l.quantity)
        .bind(l.plan.as_str())
        .bind(&l.book)
        .bind(l.price_version_id)
        .bind(l.unit_price_micros)
        .bind(l.amount_micros)
        .bind(l.currency.as_deref())
        .bind(l.status.as_str())
        .bind(Value::Object(l.tags.clone()))
        .bind(l.rated_at)
        .execute(&mut **tx)
        .await
        .map_err(db_err)?;
    Ok(done.rows_affected())
}

#[derive(sqlx::FromRow)]
struct LineRow {
    usage_record_id: Uuid,
    account_id: Uuid,
    workspace_id: Option<Uuid>,
    usage_hour: DateTime<Utc>,
    meter: String,
    unit: String,
    product: Option<String>,
    quantity: f64,
    plan: String,
    book: String,
    price_version_id: Option<Uuid>,
    unit_price_micros: i64,
    amount_micros: i64,
    currency: Option<String>,
    status: String,
    tags: Value,
    rated_at: DateTime<Utc>,
    invoice_id: Option<Uuid>,
}

impl LineRow {
    fn into_domain(self) -> AppResult<RatedLine> {
        Ok(RatedLine {
            usage_record_id: self.usage_record_id,
            account_id: self.account_id,
            workspace_id: self.workspace_id,
            usage_hour: self.usage_hour,
            meter: self.meter,
            unit: self.unit,
            product: self.product,
            quantity: self.quantity,
            plan: PlanKind::parse(&self.plan).map_err(|e| corrupt("plan", e))?,
            book: self.book,
            price_version_id: self.price_version_id,
            unit_price_micros: self.unit_price_micros,
            amount_micros: self.amount_micros,
            currency: self.currency,
            status: RateStatus::parse(&self.status).map_err(|e| corrupt("rating status", e))?,
            tags: match self.tags {
                Value::Object(m) => m,
                _ => serde_json::Map::new(),
            },
            rated_at: self.rated_at,
            invoice_id: self.invoice_id,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    day: Option<DateTime<Utc>>,
    account_id: Option<Uuid>,
    workspace_id: Option<Uuid>,
    meter: Option<String>,
    unit: Option<String>,
    product: Option<String>,
    plan: Option<String>,
    quantity: f64,
    amount_micros: i64,
    lines: i64,
}

/// SELECT and GROUP BY of a summary: every group column, NULL when not grouped.
fn summary_sql(groups: &[RatedGroup]) -> String {
    let has = |g| groups.contains(&g);
    let cols = [
        (
            RatedGroup::Day,
            "date_trunc('day', usage_hour AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
            "NULL::timestamptz",
            "day",
        ),
        (
            RatedGroup::Account,
            "account_id",
            "NULL::uuid",
            "account_id",
        ),
        (
            RatedGroup::Workspace,
            "workspace_id",
            "NULL::uuid",
            "workspace_id",
        ),
        (RatedGroup::Meter, "meter", "NULL::text", "meter"),
        (RatedGroup::Meter, "unit", "NULL::text", "unit"),
        (RatedGroup::Product, "product", "NULL::text", "product"),
        (RatedGroup::Plan, "plan", "NULL::text", "plan"),
    ];
    let mut select = Vec::new();
    let mut group = Vec::new();
    for (g, expr, null, name) in cols {
        if has(g) {
            select.push(format!("{expr} AS {name}"));
            group.push(expr.to_string());
        } else {
            select.push(format!("{null} AS {name}"));
        }
    }
    let group_by = if group.is_empty() {
        String::new()
    } else {
        format!(" GROUP BY {}", group.join(", "))
    };
    format!(
        "SELECT {}, coalesce(sum(quantity), 0)::float8 AS quantity, \
         coalesce(sum(amount_micros), 0)::bigint AS amount_micros, count(*) AS lines \
         FROM platform.billing_rated_usage WHERE usage_hour >= $1 AND usage_hour < $2 \
         AND ($3::uuid IS NULL OR account_id = $3) AND ($4::uuid IS NULL OR workspace_id = $4) \
         AND ($5::text IS NULL OR meter = $5){group_by} ORDER BY 1, 2, 3, 4, 6, 7",
        select.join(", ")
    )
}

#[async_trait]
impl RatedLedger for PgBillingStore {
    async fn rating_cursor(&self) -> AppResult<i64> {
        let seq: Option<i64> =
            sqlx::query_scalar("SELECT seq FROM platform.billing_cursors WHERE name = $1")
                .bind(CURSOR)
                .fetch_optional(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(seq.unwrap_or(0))
    }

    async fn save_rated(&self, lines: &[RatedLine], cursor: i64) -> AppResult<u64> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let sql = format!("{INSERT} ON CONFLICT (usage_record_id) DO NOTHING");
        let mut new = 0;
        for l in lines {
            new += insert(&mut tx, &sql, l).await?;
        }
        sqlx::query(
            "INSERT INTO platform.billing_cursors AS c (name, seq, updated_at) VALUES ($1, $2, now()) \
             ON CONFLICT (name) DO UPDATE SET seq = greatest(c.seq, excluded.seq), updated_at = now()",
        )
        .bind(CURSOR)
        .bind(cursor)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(new)
    }

    async fn rerate(&self, lines: &[RatedLine]) -> AppResult<u64> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let sql = format!("{INSERT}{RERATE}");
        let mut written = 0;
        for l in lines {
            written += insert(&mut tx, &sql, l).await?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(written)
    }

    async fn unbilled(&self, account: Uuid, before: DateTime<Utc>) -> AppResult<Vec<RatedLine>> {
        let rows: Vec<LineRow> = sqlx::query_as(
            "SELECT usage_record_id, account_id, workspace_id, usage_hour, meter, unit, product, \
             quantity, plan, book, price_version_id, unit_price_micros, amount_micros, currency, \
             status, tags, rated_at, invoice_id FROM platform.billing_rated_usage \
             WHERE account_id = $1 AND invoice_id IS NULL AND usage_hour < $2",
        )
        .bind(account)
        .bind(before)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.into_iter().map(LineRow::into_domain).collect()
    }

    async fn rated_summary(
        &self,
        filter: &RatedFilter,
        groups: &[RatedGroup],
    ) -> AppResult<Vec<RatedRow>> {
        let rows: Vec<SummaryRow> = sqlx::query_as(&summary_sql(groups))
            .bind(filter.start)
            .bind(filter.end)
            .bind(filter.account_id)
            .bind(filter.workspace_id)
            .bind(filter.meter.as_deref())
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .filter(|r| r.lines > 0)
            .map(|r| RatedRow {
                day: r.day,
                account_id: r.account_id,
                workspace_id: r.workspace_id,
                meter: r.meter,
                unit: r.unit,
                product: r.product,
                plan: r.plan,
                quantity: r.quantity,
                amount_micros: r.amount_micros,
                lines: r.lines,
            })
            .collect())
    }

    async fn spent(
        &self,
        account: Uuid,
        scope: &BudgetScope,
        (from, to): (DateTime<Utc>, DateTime<Utc>),
    ) -> AppResult<i64> {
        let (workspace, tag_key, tag_value) = match scope {
            BudgetScope::Account => (None, None, None),
            BudgetScope::Workspace(w) => (Some(*w), None, None),
            BudgetScope::Tag { key, value } => (None, Some(key.as_str()), Some(value.as_str())),
        };
        sqlx::query_scalar(
            "SELECT coalesce(sum(amount_micros), 0)::bigint FROM platform.billing_rated_usage \
             WHERE account_id = $1 AND usage_hour >= $2 AND usage_hour < $3 \
             AND ($4::uuid IS NULL OR workspace_id = $4) \
             AND ($5::text IS NULL OR coalesce(tags ->> $5, '') = $6)",
        )
        .bind(account)
        .bind(from)
        .bind(to)
        .bind(workspace)
        .bind(tag_key)
        .bind(tag_value)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ungrouped_columns_are_nulls_and_meter_brings_its_unit() {
        let sql = summary_sql(&[RatedGroup::Meter, RatedGroup::Account]);
        assert!(sql.contains("GROUP BY account_id, meter, unit"));
        assert!(sql.contains("NULL::timestamptz AS day"));
        let none = summary_sql(&[]);
        assert!(!none.contains("GROUP BY"));
    }
}
