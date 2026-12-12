//! Requests for the phase-9 securables and their validation: what a
//! create or update may carry per type, parsed into domain specs.

use std::collections::BTreeMap;

use lake_kernel::application::{AppError, AppResult};

use crate::domain::kafka::check_kafka_options;
use crate::domain::objects::{
    ConnectionType, CredentialKind, FunctionParam, VolumeType, check_options,
};
use crate::domain::{ObjectSpec, SecurableKind};

/// What a create request names per type (openapi Create* schemas).
#[derive(Clone, Debug)]
pub enum SpecRequest {
    Volume {
        volume_type: String,
        storage_location: Option<String>,
    },
    Function {
        input_params: Vec<FunctionParam>,
        data_type: String,
        routine_body: Option<String>,
        routine_definition: String,
    },
    RegisteredModel,
    StorageCredential {
        kind: String,
        role_arn: Option<String>,
        access_key_id: Option<String>,
        secret_access_key: Option<String>,
        read_only: bool,
    },
    ExternalLocation {
        url: String,
        credential_name: String,
        read_only: bool,
    },
    Connection {
        connection_type: String,
        options: BTreeMap<String, String>,
    },
    ServiceCredential {
        role_arn: String,
    },
}

impl SpecRequest {
    /// The type the request creates.
    pub fn kind(&self) -> SecurableKind {
        match self {
            SpecRequest::Volume { .. } => SecurableKind::Volume,
            SpecRequest::Function { .. } => SecurableKind::Function,
            SpecRequest::RegisteredModel => SecurableKind::RegisteredModel,
            SpecRequest::StorageCredential { .. } => SecurableKind::StorageCredential,
            SpecRequest::ExternalLocation { .. } => SecurableKind::ExternalLocation,
            SpecRequest::Connection { .. } => SecurableKind::Connection,
            SpecRequest::ServiceCredential { .. } => SecurableKind::ServiceCredential,
        }
    }
}

/// A create request: parent names (schema types only), name, comment, spec.
#[derive(Clone, Debug)]
pub struct NewObject {
    pub catalog_name: Option<String>,
    pub schema_name: Option<String>,
    pub name: String,
    pub comment: Option<String>,
    pub spec: SpecRequest,
}

/// An update request (openapi Update* schemas); absent means unchanged.
#[derive(Clone, Debug, Default)]
pub struct ObjectUpdate {
    pub new_name: Option<String>,
    pub owner: Option<String>,
    pub comment: Option<String>,
    pub read_only: Option<bool>,
    pub url: Option<String>,
    pub options: Option<BTreeMap<String, String>>,
}

fn invalid(msg: impl std::fmt::Display) -> AppError {
    AppError::invalid(format!("INVALID_PARAMETER_VALUE: {msg}"))
}

fn required(value: Option<&String>, what: &str) -> AppResult<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(format!("{what} is required")))
}

pub(super) fn volume_type(raw: &str) -> AppResult<VolumeType> {
    match raw.to_ascii_uppercase().as_str() {
        "MANAGED" => Ok(VolumeType::Managed),
        "EXTERNAL" => Ok(VolumeType::External),
        other => Err(invalid(format!(
            "volume_type {other} is not MANAGED or EXTERNAL"
        ))),
    }
}

fn connection_type(raw: &str) -> AppResult<ConnectionType> {
    match raw.to_ascii_uppercase().as_str() {
        "POSTGRESQL" => Ok(ConnectionType::Postgresql),
        "MYSQL" => Ok(ConnectionType::Mysql),
        "HTTP" => Ok(ConnectionType::Http),
        "OPENAI_COMPATIBLE" => Ok(ConnectionType::OpenaiCompatible),
        "KAFKA" => Ok(ConnectionType::Kafka),
        other => Err(invalid(format!("connection_type {other} is not supported"))),
    }
}

/// A storage credential's spec. Secret keys never reach the control plane
/// (P-BOUNDARY-01): an access-key credential keeps only its key id here.
pub(super) fn storage_credential(
    kind: &str,
    role_arn: Option<&String>,
    access_key_id: Option<&String>,
    secret_access_key: Option<&String>,
    read_only: bool,
) -> AppResult<ObjectSpec> {
    if secret_access_key.is_some_and(|s| !s.is_empty()) {
        return Err(invalid(
            "secret_access_key is not accepted: storage secrets stay in the data plane",
        ));
    }
    let kind = match kind {
        "s3_role" => CredentialKind::S3Role,
        "s3_access_key" => CredentialKind::S3AccessKey,
        other => {
            return Err(invalid(format!(
                "kind {other} is not s3_role or s3_access_key"
            )));
        }
    };
    let (role_arn, access_key_id) = match kind {
        CredentialKind::S3Role => (Some(required(role_arn, "role_arn")?), None),
        CredentialKind::S3AccessKey => (None, Some(required(access_key_id, "access_key_id")?)),
    };
    Ok(ObjectSpec::StorageCredential {
        kind,
        role_arn,
        access_key_id,
        read_only,
    })
}

/// A function's spec: a SQL expression with typed parameters.
pub(super) fn function(
    input_params: &[FunctionParam],
    data_type: &str,
    routine_body: Option<&str>,
    routine_definition: &str,
) -> AppResult<ObjectSpec> {
    if routine_body.is_some_and(|b| !b.eq_ignore_ascii_case("SQL")) {
        return Err(invalid("routine_body must be SQL"));
    }
    if data_type.trim().is_empty() || routine_definition.trim().is_empty() {
        return Err(invalid("data_type and routine_definition are required"));
    }
    for p in input_params {
        crate::domain::objects::object_name(&p.name)?;
        if p.type_text.trim().is_empty() {
            return Err(invalid(format!("parameter {} has no type_text", p.name)));
        }
    }
    Ok(ObjectSpec::Function {
        input_params: input_params.to_vec(),
        data_type: data_type.trim().to_string(),
        routine_definition: routine_definition.to_string(),
    })
}

/// A connection's spec: its type and non-secret options.
/// A service credential's spec: its role, required.
pub(super) fn service_credential(role_arn: &str) -> AppResult<ObjectSpec> {
    if role_arn.trim().is_empty() {
        return Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: role_arn is required",
        ));
    }
    Ok(ObjectSpec::ServiceCredential {
        role_arn: role_arn.trim().to_string(),
    })
}

pub(super) fn connection(
    raw_type: &str,
    options: &BTreeMap<String, String>,
) -> AppResult<ObjectSpec> {
    check_options(options)?;
    let connection_type = connection_type(raw_type)?;
    check_type_options(connection_type, options)?;
    Ok(ObjectSpec::Connection {
        connection_type,
        options: options.clone(),
    })
}

/// The rules a connection type adds to its options (KAFKA, ADR-031).
fn check_type_options(
    connection_type: ConnectionType,
    options: &BTreeMap<String, String>,
) -> AppResult<()> {
    if connection_type == ConnectionType::Kafka {
        check_kafka_options(options)?;
    }
    Ok(())
}

/// Fields an update may change on this spec; anything else is refused.
pub(super) fn apply_update(spec: &mut ObjectSpec, req: &ObjectUpdate) -> AppResult<()> {
    match spec {
        ObjectSpec::StorageCredential { read_only, .. } => {
            if let Some(r) = req.read_only {
                *read_only = r;
            }
        }
        ObjectSpec::ExternalLocation { read_only, .. } => {
            if let Some(r) = req.read_only {
                *read_only = r;
            }
        }
        ObjectSpec::Connection {
            options,
            connection_type,
        } => {
            if let Some(new) = &req.options {
                check_options(new)?;
                check_type_options(*connection_type, new)?;
                *options = new.clone();
            }
        }
        _ => {
            if req.read_only.is_some() || req.url.is_some() || req.options.is_some() {
                return Err(invalid(format!(
                    "a {} has no read_only, url or options",
                    spec.kind().as_str()
                )));
            }
        }
    }
    Ok(())
}
