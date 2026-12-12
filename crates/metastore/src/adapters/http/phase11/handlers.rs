//! Handlers of the phase 11 operations: staff ones under /1.0/platform
//! (`devplatform:` tokens, PlatformCaller), account ones under
//! /1.0/lake/account and /1.0/lake/notices (ordinary tokens, Caller).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::Utc;
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::{Caller, PlatformCaller};
use super::super::error::UcError;
use super::dto::*;
use super::fleet_dto::*;
use crate::application::platform::fleet::SettingsChange;

type Res<T> = Result<Json<T>, UcError>;

pub async fn platform_usage(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<UsageQueryDto>,
) -> Res<UsageSummaryDto> {
    let out = s.services.ops.usage.platform(&name, &q.into()).await?;
    Ok(Json(UsageSummaryDto::of(out)))
}

pub async fn run_rollup(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let n = s.services.ops.usage.run_now(&name).await?;
    Ok(Json(json!({ "records": n })))
}

pub async fn list_staff(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let staff: Vec<Value> = s
        .services
        .ops
        .staff
        .list(&name)?
        .into_iter()
        .map(|m| {
            let roles: Vec<&str> = m.roles.iter().map(|r| r.as_str()).collect();
            json!({ "name": m.name, "roles": roles })
        })
        .collect();
    Ok(Json(json!({ "staff": staff })))
}

pub async fn platform_audit(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<AuditQueryDto>,
) -> Res<Value> {
    let (events, next) = s
        .services
        .ops
        .staff
        .audit(
            &name,
            q.account_id.as_deref(),
            q.actor.as_deref(),
            (q.max_results, q.page_token.as_deref()),
        )
        .await?;
    let events: Vec<StaffActionDto> = events.into_iter().map(Into::into).collect();
    Ok(Json(json!({ "events": events, "next_page_token": next })))
}

fn support_list(items: Vec<crate::domain::platform_ops::support::SupportAccess>) -> Value {
    let now = Utc::now();
    let requests: Vec<SupportAccessDto> = items
        .into_iter()
        .map(|a| SupportAccessDto::of(a, now))
        .collect();
    json!({ "requests": requests })
}

pub async fn list_support(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<AccountFilterDto>,
) -> Res<Value> {
    let items = s
        .services
        .ops
        .support
        .list_platform(&name, q.account_id.as_deref())
        .await?;
    Ok(Json(support_list(items)))
}

pub async fn request_support(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<RequestSupportDto>,
) -> Result<(StatusCode, Json<SupportAccessDto>), UcError> {
    let a = s
        .services
        .ops
        .support
        .request(&name, &b.account_id, (&b.reason, b.duration_hours))
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(SupportAccessDto::of(a, Utc::now())),
    ))
}

pub async fn withdraw_support(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<SupportAccessDto> {
    let a = s.services.ops.support.withdraw(&name, &id).await?;
    Ok(Json(SupportAccessDto::of(a, Utc::now())))
}

pub async fn support_view(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<SupportViewDto> {
    let v = s.services.ops.support.view(&name, &id).await?;
    Ok(Json(SupportViewDto::of(v, Utc::now())))
}

pub async fn list_closures(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    let items: Vec<ClosureDto> = s
        .services
        .ops
        .lifecycle
        .list_open(&name)
        .await?
        .into_iter()
        .map(Into::into)
        .collect();
    Ok(Json(json!({ "closures": items })))
}

pub async fn confirm_closure(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<ClosureDto> {
    let c = s.services.ops.lifecycle.confirm(&name, &id).await?;
    Ok(Json(c.into()))
}

pub async fn cancel_closure(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<ClosureDto> {
    let c = s.services.ops.lifecycle.cancel(&name, &id).await?;
    Ok(Json(c.into()))
}

fn notices(items: Vec<crate::domain::platform_ops::notices::Notice>) -> Value {
    let now = Utc::now();
    let items: Vec<NoticeDto> = items.into_iter().map(|n| NoticeDto::of(n, now)).collect();
    json!({ "notices": items })
}

pub async fn list_notices(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<Value> {
    Ok(Json(notices(s.services.ops.notices.list(&name).await?)))
}

pub async fn publish_notice(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<PublishNoticeDto>,
) -> Result<(StatusCode, Json<NoticeDto>), UcError> {
    let n = s.services.ops.notices.publish(&name, &b.into()).await?;
    Ok((StatusCode::CREATED, Json(NoticeDto::of(n, Utc::now()))))
}

pub async fn withdraw_notice(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Result<StatusCode, UcError> {
    s.services.ops.notices.withdraw(&name, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_fleet(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<FleetDto> {
    Ok(Json(s.services.ops.fleet.overview(&name).await?.into()))
}

pub async fn create_release(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<CreateReleaseDto>,
) -> Result<(StatusCode, Json<ReleaseDto>), UcError> {
    let r = s
        .services
        .ops
        .fleet
        .create_release(&name, (&b.version, &b.channel, &b.notes))
        .await?;
    Ok((StatusCode::CREATED, Json(r.into())))
}

pub async fn promote_release(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<PromoteReleaseDto>,
) -> Res<ReleaseDto> {
    let r = s.services.ops.fleet.promote(&name, &id, &b.ring).await?;
    Ok(Json(r.into()))
}

pub async fn update_fleet_settings(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<UpdateFleetSettingsDto>,
) -> Res<FleetSettingsDto> {
    let change = SettingsChange {
        channel: b.release_channel,
        ring: b.ring,
        window: b.maintenance_window.map(Into::into),
    };
    let out = s
        .services
        .ops
        .fleet
        .update_settings(&name, &id, &change)
        .await?;
    Ok(Json(out.into()))
}

pub async fn set_feature_flag(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path((id, flag)): Path<(String, String)>,
    Json(b): Json<SetFlagDto>,
) -> Res<FeatureFlagDto> {
    let f = s
        .services
        .ops
        .fleet
        .set_flag(&name, &id, &flag, b.enabled)
        .await?;
    Ok(Json(f.into()))
}

// The account console's side.

pub async fn account_usage(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<UsageQueryDto>,
) -> Res<UsageSummaryDto> {
    let out = s.services.ops.usage.account(&p, &q.into()).await?;
    Ok(Json(UsageSummaryDto::of(out)))
}

pub async fn account_support(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let items = s.services.ops.support.list_account(&p).await?;
    Ok(Json(support_list(items)))
}

async fn decide(s: AppState, p: Caller, id: String, op: &'static str) -> Res<SupportAccessDto> {
    let a = s.services.ops.support.decide(&p.0, &id, op).await?;
    Ok(Json(SupportAccessDto::of(a, Utc::now())))
}

pub async fn approve_support(
    State(s): State<AppState>,
    p: Caller,
    Path(id): Path<String>,
) -> Res<SupportAccessDto> {
    decide(s, p, id, "approveSupportAccess").await
}

pub async fn deny_support(
    State(s): State<AppState>,
    p: Caller,
    Path(id): Path<String>,
) -> Res<SupportAccessDto> {
    decide(s, p, id, "denySupportAccess").await
}

pub async fn revoke_support(
    State(s): State<AppState>,
    p: Caller,
    Path(id): Path<String>,
) -> Res<SupportAccessDto> {
    decide(s, p, id, "revokeSupportAccess").await
}

pub async fn get_closure(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    let c = s
        .services
        .ops
        .lifecycle
        .get(&p)
        .await?
        .map(ClosureDto::from);
    Ok(Json(json!({ "closure": c })))
}

pub async fn request_closure(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<RequestClosureDto>,
) -> Result<(StatusCode, Json<ClosureDto>), UcError> {
    let c = s.services.ops.lifecycle.request(&p, &b.reason).await?;
    Ok((StatusCode::CREATED, Json(c.into())))
}

pub async fn withdraw_closure(State(s): State<AppState>, Caller(p): Caller) -> Res<ClosureDto> {
    Ok(Json(s.services.ops.lifecycle.withdraw(&p).await?.into()))
}

pub async fn active_notices(State(s): State<AppState>, Caller(p): Caller) -> Res<Value> {
    Ok(Json(notices(s.services.ops.notices.active(&p).await?)))
}
