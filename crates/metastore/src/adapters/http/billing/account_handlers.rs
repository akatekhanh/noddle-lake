//! Handlers of the account console's billing operations (ordinary tokens,
//! Caller; ACCOUNT_ADMIN of the calling account).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::*;
use super::views::*;
use crate::application::platform::billing::AccountBillingOps;
use lake_billing::domain::budgets::BudgetDraft;

type Res<T> = Result<Json<T>, UcError>;

fn ops(s: &AppState) -> &AccountBillingOps {
    &s.services.ops.billing.account
}

pub async fn overview(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    Ok(Json(account_billing(&ops(&s).overview(&p).await?)))
}

pub async fn list_invoices(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let invoices = ops(&s).invoices(&p).await?;
    let v: Vec<Value> = invoices.iter().map(invoice).collect();
    Ok(Json(json!({ "invoices": v })))
}

pub async fn get_invoice(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Res<Value> {
    let (i, notes) = ops(&s).invoice(&p, &id).await?;
    Ok(Json(invoice_detail(&i, &notes)))
}

pub async fn list_credits(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let credits = ops(&s).credits(&p).await?;
    let v: Vec<Value> = credits.iter().map(credit).collect();
    Ok(Json(json!({ "credits": v })))
}

pub async fn list_budgets(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let budgets = ops(&s).budgets(&p).await?;
    let v: Vec<Value> = budgets.iter().map(budget).collect();
    Ok(Json(json!({ "budgets": v })))
}

pub async fn create_budget(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<BudgetDto>,
) -> Result<(StatusCode, Json<Value>), UcError> {
    let draft: BudgetDraft = b.into();
    let out = ops(&s).create_budget(&p, &draft).await?;
    Ok((StatusCode::CREATED, Json(budget(&out))))
}

pub async fn update_budget(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<BudgetDto>,
) -> Res<Value> {
    let draft: BudgetDraft = b.into();
    Ok(Json(budget(&ops(&s).update_budget(&p, &id, &draft).await?)))
}

pub async fn delete_budget(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    ops(&s).delete_budget(&p, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn payment_method(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let session = ops(&s).payment_method(&p).await?;
    Ok(Json(
        json!({ "url": session.url, "attached": session.attached }),
    ))
}

pub async fn rated_usage(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<RatedQueryDto>,
) -> Res<Value> {
    let out = ops(&s).rated(&p, &q.into_query()?).await?;
    Ok(Json(rated(&out)))
}

pub async fn select_plan(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<SelectPlanDto>,
) -> Res<Value> {
    Ok(Json(plan(&ops(&s).select_plan(&p, &b.plan).await?)))
}
