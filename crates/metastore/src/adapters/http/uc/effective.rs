//! getEffectivePermissions: effective privileges of one principal on a
//! securable, each with the reasons it holds them.

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Serialize;

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::PermissionsQuery;
use lake_catalog::application::permissions::{EffectivePermissions, SecurableRef};
use lake_catalog::domain::effective::{EffectivePrivilege, Source};

#[derive(Serialize)]
pub struct SourceDto {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granted: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub securable_type: &'static str,
    pub full_name: String,
}

impl From<Source> for SourceDto {
    fn from(s: Source) -> Self {
        SourceDto {
            kind: s.kind.as_str(),
            granted: s.granted.map(|p| p.name()),
            group: s.group,
            securable_type: s.securable.as_str(),
            full_name: s.full_name,
        }
    }
}

#[derive(Serialize)]
pub struct EffectivePrivilegeDto {
    pub privilege: &'static str,
    pub sources: Vec<SourceDto>,
}

impl From<EffectivePrivilege> for EffectivePrivilegeDto {
    fn from(e: EffectivePrivilege) -> Self {
        EffectivePrivilegeDto {
            privilege: e.privilege.name(),
            sources: e.sources.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct EffectivePermissionsDto {
    pub principal: String,
    pub securable_type: String,
    pub full_name: String,
    pub privileges: Vec<EffectivePrivilegeDto>,
}

pub async fn get_effective_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((securable_type, full_name)): Path<(String, String)>,
    Query(q): Query<PermissionsQuery>,
) -> Result<Json<EffectivePermissionsDto>, UcError> {
    let target = SecurableRef {
        securable_type: &securable_type,
        full_name: &full_name,
    };
    let EffectivePermissions {
        principal,
        privileges,
    } = s
        .services
        .permissions
        .effective(&p, target, q.principal.as_deref())
        .await?;
    Ok(Json(EffectivePermissionsDto {
        principal,
        securable_type: securable_type.to_ascii_lowercase(),
        full_name,
        privileges: privileges.into_iter().map(Into::into).collect(),
    }))
}
