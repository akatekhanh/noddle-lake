//! Error mapping at the HTTP edge: the UC surface answers `{error_code,
//! message}` (openapi ErrorResponse); the Iceberg surface answers the Iceberg
//! REST error model `{"error": {message, type, code}}`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::application::{AppError, Missing};

fn status(e: &AppError) -> StatusCode {
    match e {
        AppError::Unauthenticated(_) => StatusCode::UNAUTHORIZED,
        AppError::PermissionDenied(_) => StatusCode::FORBIDDEN,
        AppError::NotFound(..) => StatusCode::NOT_FOUND,
        AppError::AlreadyExists(_) | AppError::CommitConflict(_) => StatusCode::CONFLICT,
        AppError::InvalidParameter(_) => StatusCode::BAD_REQUEST,
        AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn message(e: &AppError) -> String {
    match e {
        AppError::Internal(err) => {
            tracing::error!(error = ?err, "internal error");
            "internal error".to_string()
        }
        other => other.to_string(),
    }
}

/// UC-surface error.
#[derive(Debug)]
pub struct UcError(pub AppError);

impl<E: Into<AppError>> From<E> for UcError {
    fn from(e: E) -> Self {
        UcError(e.into())
    }
}

impl IntoResponse for UcError {
    fn into_response(self) -> Response {
        let code = match &self.0 {
            AppError::Unauthenticated(_) => "UNAUTHENTICATED",
            AppError::PermissionDenied(_) => "PERMISSION_DENIED",
            AppError::NotFound(..) => "NOT_FOUND",
            AppError::AlreadyExists(_) | AppError::CommitConflict(_) => "ALREADY_EXISTS",
            AppError::InvalidParameter(_) => "INVALID_PARAMETER_VALUE",
            AppError::Internal(_) => "INTERNAL_ERROR",
        };
        let body = json!({ "error_code": code, "message": message(&self.0) });
        (status(&self.0), Json(body)).into_response()
    }
}

/// Iceberg-surface error.
#[derive(Debug)]
pub struct IcebergError(pub AppError);

impl<E: Into<AppError>> From<E> for IcebergError {
    fn from(e: E) -> Self {
        IcebergError(e.into())
    }
}

impl IntoResponse for IcebergError {
    fn into_response(self) -> Response {
        let kind = match &self.0 {
            AppError::Unauthenticated(_) => "NotAuthorizedException",
            AppError::PermissionDenied(_) => "ForbiddenException",
            AppError::NotFound(Missing::Table, _) => "NoSuchTableException",
            AppError::NotFound(Missing::Schema, _) => "NoSuchNamespaceException",
            AppError::NotFound(Missing::Catalog, _) => "NoSuchWarehouseException",
            AppError::NotFound(..) => "NotFoundException",
            AppError::AlreadyExists(_) => "AlreadyExistsException",
            AppError::CommitConflict(_) => "CommitFailedException",
            AppError::InvalidParameter(_) => "BadRequestException",
            AppError::Internal(_) => "ServerErrorException",
        };
        let status = status(&self.0);
        let body = json!({ "error": { "message": message(&self.0), "type": kind, "code": status.as_u16() } });
        (status, Json(body)).into_response()
    }
}

/// Missing or invalid credentials, per surface.
pub fn unauthenticated(iceberg: bool, msg: &str) -> Response {
    let body = if iceberg {
        json!({ "error": { "message": msg, "type": "NotAuthorizedException", "code": 401 } })
    } else {
        json!({ "error_code": "UNAUTHENTICATED", "message": msg })
    };
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

/// An unexpected failure while authenticating, per surface.
pub fn internal_response(iceberg: bool, e: AppError) -> Response {
    if iceberg {
        IcebergError(e).into_response()
    } else {
        UcError(e).into_response()
    }
}

/// SCIM-surface error (RFC 7644 section 3.12): `{schemas, status, detail}`.
#[derive(Debug)]
pub struct ScimError(pub AppError);

impl<E: Into<AppError>> From<E> for ScimError {
    fn from(e: E) -> Self {
        ScimError(e.into())
    }
}

impl IntoResponse for ScimError {
    fn into_response(self) -> Response {
        let status = status(&self.0);
        let scim_type = match &self.0 {
            AppError::AlreadyExists(_) => Some("uniqueness"),
            AppError::InvalidParameter(_) => Some("invalidValue"),
            _ => None,
        };
        let mut body = json!({
            "schemas": ["urn:ietf:params:scim:api:messages:2.0:Error"],
            "status": status.as_u16().to_string(),
            "detail": message(&self.0),
        });
        if let Some(t) = scim_type {
            body["scimType"] = json!(t);
        }
        (status, Json(body)).into_response()
    }
}
