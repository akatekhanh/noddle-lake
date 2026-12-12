//! Billing request bodies and queries (.local/tasks/bill1-openapi-draft.yaml
//! until the architect merges it). Times are epoch milliseconds, as in the
//! rest of the platform API; money is integer micros of the currency unit
//! (`*_micros`, 1 = 0.000001), whole cents on invoices and credits.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use lake_billing::application::parse_id;
use lake_billing::application::views::{RatedQuery, parse_groups};
use lake_billing::domain::budgets::BudgetDraft;
use lake_billing::domain::price_book::{MonthlyFee, NewPriceVersion, PriceEntry};
use lake_kernel::application::{AppError, AppResult};

/// Epoch ms -> a time (INVALID_PARAMETER_VALUE when out of range).
pub fn at(ms: i64, name: &str) -> AppResult<DateTime<Utc>> {
    DateTime::from_timestamp_millis(ms).ok_or_else(|| {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {name} is not a valid time"
        ))
    })
}

fn at_opt(ms: Option<i64>, name: &str) -> AppResult<Option<DateTime<Utc>>> {
    ms.map(|v| at(v, name)).transpose()
}

#[derive(Deserialize)]
pub struct PriceEntryDto {
    pub meter: String,
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
    pub unit_price_micros: i64,
}

#[derive(Deserialize)]
pub struct MonthlyFeeDto {
    pub code: String,
    #[serde(default)]
    pub description: String,
    pub amount_micros: i64,
}

#[derive(Deserialize)]
pub struct NewPriceVersionDto {
    pub book: String,
    pub plan: String,
    pub mode: String,
    pub effective_from: Option<i64>,
    pub currency: Option<String>,
    pub entries: Vec<PriceEntryDto>,
    #[serde(default)]
    pub monthly_fees: Vec<MonthlyFeeDto>,
    #[serde(default)]
    pub note: String,
}

impl NewPriceVersionDto {
    pub fn into_request(self, default_currency: &str) -> AppResult<NewPriceVersion> {
        Ok(NewPriceVersion {
            effective_from: at_opt(self.effective_from, "effective_from")?,
            book: self.book,
            plan: self.plan,
            mode: self.mode,
            currency: self
                .currency
                .unwrap_or_else(|| default_currency.to_string()),
            entries: self
                .entries
                .into_iter()
                .map(|e| PriceEntry {
                    meter: e.meter,
                    keys: e.keys,
                    unit_price_micros: e.unit_price_micros,
                })
                .collect(),
            monthly_fees: self
                .monthly_fees
                .into_iter()
                .map(|f| MonthlyFee {
                    code: f.code,
                    description: f.description,
                    amount_micros: f.amount_micros,
                })
                .collect(),
            note: self.note,
        })
    }
}

#[derive(Deserialize)]
pub struct SetPlanDto {
    pub plan: String,
    pub book: Option<String>,
}

#[derive(Deserialize)]
pub struct SelectPlanDto {
    pub plan: String,
}

#[derive(Deserialize)]
pub struct CommitmentDto {
    pub kind: String,
    pub amount_micros: i64,
    pub starts_at: i64,
    pub ends_at: i64,
}

#[derive(Deserialize)]
pub struct DunningHoldDto {
    pub until: i64,
    pub reason: String,
}

#[derive(Deserialize)]
pub struct GrantCreditDto {
    pub account_id: String,
    pub kind: String,
    pub amount_micros: i64,
    pub starts_at: Option<i64>,
    pub expires_at: i64,
    pub reason: String,
}

/// adjustInvoice (description) and issueCreditNote (reason).
#[derive(Deserialize)]
pub struct AmountDto {
    pub amount_micros: i64,
    #[serde(alias = "description")]
    pub reason: String,
}

#[derive(Deserialize)]
pub struct RerateDto {
    pub account_id: Option<String>,
    pub start_time: i64,
    pub end_time: i64,
}

#[derive(Deserialize)]
pub struct BudgetDto {
    pub name: String,
    pub scope_kind: String,
    pub scope_value: Option<String>,
    pub amount_micros: i64,
    pub thresholds: Option<Vec<u32>>,
    #[serde(default)]
    pub hard_cap: bool,
}

impl From<BudgetDto> for BudgetDraft {
    fn from(b: BudgetDto) -> Self {
        BudgetDraft {
            name: b.name,
            scope_kind: b.scope_kind,
            scope_value: b.scope_value,
            amount_micros: b.amount_micros,
            thresholds: b.thresholds,
            hard_cap: b.hard_cap,
        }
    }
}

#[derive(Deserialize, Default)]
pub struct InvoiceQueryDto {
    pub account_id: Option<String>,
    pub status: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct AccountFilterDto {
    pub account_id: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct RatedQueryDto {
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub group_by: Option<String>,
    pub account_id: Option<String>,
    pub workspace_id: Option<String>,
    pub meter: Option<String>,
}

fn optional_id(raw: Option<String>, what: &'static str) -> AppResult<Option<Uuid>> {
    raw.filter(|s| !s.is_empty())
        .map(|s| parse_id(&s, what))
        .transpose()
}

impl RatedQueryDto {
    pub fn into_query(self) -> AppResult<RatedQuery> {
        Ok(RatedQuery {
            start: at_opt(self.start_time, "start_time")?,
            end: at_opt(self.end_time, "end_time")?,
            groups: parse_groups(self.group_by.as_deref())?,
            account_id: optional_id(self.account_id, "account_id")?,
            workspace_id: optional_id(self.workspace_id, "workspace_id")?,
            meter: self.meter.filter(|m| !m.is_empty()),
        })
    }
}
