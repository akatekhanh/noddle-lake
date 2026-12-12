//! UC surface: permissions and temporary table credentials.

use axum::Json;
use axum::extract::{Path, Query, State};
use serde_json::{Value, json};

use super::super::AppState;
use super::super::auth::Caller;
use super::super::error::UcError;
use super::dto::{
    GenerateTemporaryTableCredential, PermissionsList, PermissionsQuery, UpdatePermissions,
};
use lake_catalog::application::credentials::TableOperation;
use lake_catalog::application::permissions::SecurableRef;
use lake_catalog::ports::VendedCredential;

use super::super::iceberg::dto::STORAGE_GRANT_KEY;

pub async fn get_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((securable_type, full_name)): Path<(String, String)>,
    Query(q): Query<PermissionsQuery>,
) -> Result<Json<PermissionsList>, UcError> {
    let list = s
        .services
        .permissions
        .get(
            &p,
            SecurableRef {
                securable_type: &securable_type,
                full_name: &full_name,
            },
            q.principal.as_deref(),
        )
        .await?;
    Ok(Json(list.into()))
}

pub async fn update_permissions(
    State(s): State<AppState>,
    Caller(p): Caller,
    Path((securable_type, full_name)): Path<(String, String)>,
    Json(b): Json<UpdatePermissions>,
) -> Result<Json<PermissionsList>, UcError> {
    let list = s
        .services
        .permissions
        .update(
            &p,
            SecurableRef {
                securable_type: &securable_type,
                full_name: &full_name,
            },
            b.into_changes(),
        )
        .await?;
    Ok(Json(list.into()))
}

pub async fn temporary_table_credentials(
    State(s): State<AppState>,
    Caller(p): Caller,
    Json(b): Json<GenerateTemporaryTableCredential>,
) -> Result<Json<Value>, UcError> {
    let op = TableOperation::parse(&b.operation)?;
    let tc = s
        .services
        .credentials
        .temporary_table_credentials(&p, &b.table_id, op)
        .await?;
    Ok(Json(credential_body(&tc.credential, &tc.url)))
}

/// UC shape for minted keys; in hybrid the signed grant under the same key
/// as the Iceberg config (the agent's catalog proxy swaps it).
fn credential_body(credential: &VendedCredential, url: &str) -> Value {
    match credential {
        VendedCredential::Keys(c) => json!({
            "aws_temp_credentials": {
                "access_key_id": c.access_key_id,
                "secret_access_key": c.secret_access_key,
                "session_token": c.session_token,
            },
            "external_location_settings": {
                "s3_compatible": { "endpoint": c.endpoint, "region": c.region, "path_style_access": c.path_style },
            },
            "expiration_time": c.expires_at.timestamp_millis(),
            "url": url,
        }),
        VendedCredential::Grant(g) => json!({
            STORAGE_GRANT_KEY: g.token,
            "expiration_time": g.expires_at.timestamp_millis(),
            "url": url,
        }),
    }
}
