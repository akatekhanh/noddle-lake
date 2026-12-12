//! Handlers of the platform API's billing operations (`devplatform:`
//! tokens, PlatformCaller) and of the payment provider's webhook.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::PlatformCaller;
use super::super::error::UcError;
use super::dto::*;
use super::views::*;
use crate::application::platform::billing::{BillingOps, CommitmentRequest, CycleSummary};
use lake_billing::domain::credits::CreditGrant;

type Res<T> = Result<Json<T>, UcError>;
type Created = Result<(StatusCode, Json<Value>), UcError>;

fn ops(s: &AppState) -> &BillingOps {
    &s.services.ops.billing
}

pub async fn list_price_books(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let versions = ops(&s).price_books(&name).await?;
    let v: Vec<Value> = versions.iter().map(price_version).collect();
    Ok(Json(json!({ "versions": v })))
}

pub async fn create_price_version(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<NewPriceVersionDto>,
) -> Created {
    let o = ops(&s);
    let request = b.into_request(&o.engine().default_currency)?;
    let v = o.create_price_version(&name, &request).await?;
    Ok((StatusCode::CREATED, Json(price_version(&v))))
}

pub async fn list_accounts(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let lines = ops(&s).accounts(&name).await?;
    let v: Vec<Value> = lines.iter().map(account_line).collect();
    Ok(Json(json!({ "accounts": v })))
}

pub async fn get_account(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<Value> {
    Ok(Json(account_billing(&ops(&s).account(&name, &id).await?)))
}

pub async fn set_plan(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<SetPlanDto>,
) -> Res<Value> {
    let p = ops(&s)
        .set_plan(&name, &id, (&b.plan, b.book.as_deref()))
        .await?;
    Ok(Json(plan(&p)))
}

pub async fn create_commitment(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<CommitmentDto>,
) -> Created {
    let r = CommitmentRequest {
        kind: &b.kind,
        amount_micros: b.amount_micros,
        starts_at: at(b.starts_at, "starts_at")?,
        ends_at: at(b.ends_at, "ends_at")?,
    };
    let c = ops(&s).commit(&name, &id, &r).await?;
    Ok((StatusCode::CREATED, Json(commitment(&c))))
}

pub async fn set_dunning_hold(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<DunningHoldDto>,
) -> Res<Value> {
    let p = ops(&s)
        .hold(&name, &id, (at(b.until, "until")?, &b.reason))
        .await?;
    Ok(Json(profile(&p)))
}

pub async fn list_credits(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<AccountFilterDto>,
) -> Res<Value> {
    let o = ops(&s);
    let credits = o.credits(&name, q.account_id.as_deref()).await?;
    let v: Vec<Value> = credits.iter().map(credit).collect();
    Ok(Json(json!({ "credits": v })))
}

pub async fn grant_credit(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<GrantCreditDto>,
) -> Created {
    let grant = CreditGrant {
        kind: &b.kind,
        amount_micros: b.amount_micros,
        starts_at: match b.starts_at {
            Some(t) => at(t, "starts_at")?,
            None => chrono::Utc::now(),
        },
        expires_at: at(b.expires_at, "expires_at")?,
        reason: &b.reason,
    };
    let c = ops(&s).grant_credit(&name, &b.account_id, &grant).await?;
    Ok((StatusCode::CREATED, Json(credit(&c))))
}

pub async fn list_invoices(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<InvoiceQueryDto>,
) -> Res<Value> {
    let filter = (q.account_id.as_deref(), q.status.as_deref());
    let invoices = ops(&s).invoices(&name, filter).await?;
    let v: Vec<Value> = invoices.iter().map(invoice).collect();
    Ok(Json(json!({ "invoices": v })))
}

pub async fn get_invoice(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<Value> {
    let (i, notes) = ops(&s).invoice(&name, &id).await?;
    Ok(Json(invoice_detail(&i, &notes)))
}

pub async fn adjust_invoice(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<AmountDto>,
) -> Res<Value> {
    let i = ops(&s)
        .adjust(&name, &id, (b.amount_micros, &b.reason))
        .await?;
    Ok(Json(invoice(&i)))
}

pub async fn finalize_invoice(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<Value> {
    Ok(Json(invoice(&ops(&s).finalize(&name, &id).await?)))
}

pub async fn issue_credit_note(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<AmountDto>,
) -> Created {
    let (i, note) = ops(&s)
        .credit_note(&name, &id, (b.amount_micros, &b.reason))
        .await?;
    let body = json!({ "invoice": invoice(&i), "credit_note": credit_note(&note) });
    Ok((StatusCode::CREATED, Json(body)))
}

pub async fn mark_paid(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<Value> {
    Ok(Json(invoice(&ops(&s).mark_paid(&name, &id).await?)))
}

pub async fn dunning_queue(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let queue = ops(&s).dunning(&name).await?;
    let v: Vec<Value> = queue.iter().map(dunning_entry).collect();
    Ok(Json(json!({ "entries": v })))
}

fn cycle(c: &CycleSummary) -> Value {
    json!({
        "rated": c.rated, "drafted": c.drafted, "finalized": c.finalized, "pushed": c.pushed,
        "reminders": c.reminders, "suspended": c.suspended, "trials_ended": c.trials_ended,
        "budget_alerts": c.budget_alerts, "errors": c.errors,
    })
}

pub async fn run_cycle(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    Ok(Json(cycle(&ops(&s).run_cycle(&name).await?)))
}

pub async fn rerate(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<RerateDto>,
) -> Res<Value> {
    let n = ops(&s)
        .rerate(
            &name,
            b.account_id.as_deref(),
            (at(b.start_time, "start_time")?, at(b.end_time, "end_time")?),
        )
        .await?;
    Ok(Json(json!({ "lines": n })))
}

pub async fn rated_usage(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<RatedQueryDto>,
) -> Res<Value> {
    let out = ops(&s).rated(&name, &q.into_query()?).await?;
    Ok(Json(rated(&out)))
}

/// The header a provider signs its webhooks in.
fn signature_header(provider: &str) -> &'static str {
    match provider {
        "stripe" => "stripe-signature",
        _ => "x-billing-signature",
    }
}

pub async fn webhook(
    State(s): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Res<Value> {
    let signature = headers
        .get(signature_header(&provider))
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let outcome = ops(&s).webhook(&provider, &body, signature).await?;
    Ok(Json(json!({ "outcome": outcome.as_str() })))
}
