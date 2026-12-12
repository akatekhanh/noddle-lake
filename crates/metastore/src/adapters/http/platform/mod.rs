//! The platform plane under /api/1.0/platform (ADR-024): accounts for
//! platform admins (`devplatform:` tokens) and the byoc deployments' pull
//! and report (`deployment:` tokens). Also the account console's tenancy
//! operations under /api/1.0/lake/account, which take ordinary tokens.

pub mod dto;

use crate::domain::data_plane::PlaneUrls;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;

use super::AppState;
use super::auth::{Caller, DeploymentCaller, PlatformCaller};
use super::error::UcError;
use crate::application::tenancy::data_planes::AgentChange;
use dto::*;
use lake_kernel::application::PageRequest;

type Res<T> = Result<Json<T>, UcError>;

pub async fn get_platform_principal(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
) -> Res<PlatformPrincipalDto> {
    let me = s.services.platform.me(&name)?;
    Ok(Json(PlatformPrincipalDto {
        name: me.name,
        platform_admin: me.platform_admin,
        roles: me.roles.iter().map(|r| r.as_str()).collect(),
    }))
}

pub async fn list_accounts(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Query(q): Query<ListAccountsQuery>,
) -> Res<AccountsPage> {
    let page = PageRequest {
        max_results: q.max_results,
        page_token: q.page_token,
    };
    let (items, next) = s
        .services
        .platform
        .list(&name, q.status.as_deref(), page)
        .await?;
    Ok(Json(AccountsPage {
        accounts: items.into_iter().map(Into::into).collect(),
        next_page_token: next,
    }))
}

pub async fn create_account(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Json(b): Json<CreateAccountDto>,
) -> Result<(StatusCode, Json<AccountDto>), UcError> {
    let created = s.services.platform.create(&name, &b.into()).await?;
    let mut dto = AccountDto::from(created.view);
    dto.deployment_token = created.deployment_token;
    Ok((StatusCode::CREATED, Json(dto)))
}

pub async fn get_account(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
) -> Res<AccountDto> {
    Ok(Json(s.services.platform.get(&name, &id).await?.into()))
}

pub async fn update_account(
    State(s): State<AppState>,
    PlatformCaller(name): PlatformCaller,
    Path(id): Path<String>,
    Json(b): Json<UpdateAccountDto>,
) -> Res<AccountDto> {
    let change = b.into();
    Ok(Json(
        s.services
            .platform
            .update(&name, &id, &change)
            .await?
            .into(),
    ))
}

pub async fn get_deployment_record(
    State(s): State<AppState>,
    DeploymentCaller(token): DeploymentCaller,
    Path(id): Path<String>,
) -> Res<AccountDto> {
    Ok(Json(
        s.services
            .platform
            .deployment_record(&id, &token)
            .await?
            .into(),
    ))
}

pub async fn report_deployment_health(
    State(s): State<AppState>,
    DeploymentCaller(token): DeploymentCaller,
    Path(id): Path<String>,
    Json(b): Json<DeploymentReportDto>,
) -> Result<StatusCode, UcError> {
    s.services.platform.report(&id, &token, &b.into()).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_account_summary(State(s): State<AppState>, Caller(p): Caller) -> Res<AccountDto> {
    Ok(Json(s.services.tenancy.summary(&p).await?.into()))
}

pub async fn list_data_plane_registrations(
    State(s): State<AppState>,
    Caller(p): Caller,
) -> Res<DataPlanesList> {
    let planes = s.services.data_planes.registrations(&p).await?;
    Ok(Json(DataPlanesList {
        data_planes: planes.into_iter().map(Into::into).collect(),
    }))
}

pub async fn register_data_plane(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<RegisterDataPlaneDto>,
) -> Result<(StatusCode, Json<DataPlaneDto>), UcError> {
    let plane = s
        .services
        .data_planes
        .register_with(
            &p,
            (&b.name, &b.agent_identity),
            PlaneUrls {
                gateway_url: b.gateway_url,
                ai_gateway_url: b.ai_gateway_url,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(plane.into())))
}

pub async fn update_data_plane_agents(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path(id): Path<String>,
    Json(b): Json<UpdateAgentsDto>,
) -> Res<DataPlaneDto> {
    let change = AgentChange {
        add: b.add,
        revoke: b.revoke,
    };
    Ok(Json(
        s.services
            .data_planes
            .update_agents(&p, &id, &change)
            .await?
            .into(),
    ))
}
