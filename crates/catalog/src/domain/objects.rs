//! The phase-9 securables (business-spec securables, architecture.yaml
//! rollout.phase_9): volumes, functions, registered models with versions
//! and aliases, storage credentials, external locations, connections and
//! service credentials. One entity carries what every type shares (name,
//! parent, owner, comment, audit); `ObjectSpec` carries what is its own.
//!
//! Secrets never live here (P-BOUNDARY-01): a storage credential keeps its
//! role and access key id, a connection only its non-secret options.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lake_kernel::domain::{DomainError, Name};

use super::securable::{Audit, StorageLayout, split_s3_url};
use super::{SecurableKind, descriptor};

/// The types this module stores (every served phase-9 securable).
pub const OBJECT_KINDS: [SecurableKind; 7] = [
    SecurableKind::Volume,
    SecurableKind::Function,
    SecurableKind::RegisteredModel,
    SecurableKind::StorageCredential,
    SecurableKind::ExternalLocation,
    SecurableKind::Connection,
    SecurableKind::ServiceCredential,
];

/// Whether `kind` is one of the phase-9 object types.
pub fn is_object(kind: SecurableKind) -> bool {
    OBJECT_KINDS.contains(&kind)
}

/// Whether objects of `kind` live in a schema (else in the metastore).
pub fn in_schema(kind: SecurableKind) -> bool {
    descriptor(kind).parent == Some(SecurableKind::Schema)
}

/// Option keys of a connection that hold secrets: they belong to the data
/// plane and are refused here (P-BOUNDARY-01).
pub const SECRET_OPTION_KEYS: [&str; 7] = [
    "password",
    "api_key",
    "secret",
    "token",
    "client_secret",
    "private_key",
    "secret_access_key",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VolumeType {
    Managed,
    External,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    S3Role,
    S3AccessKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConnectionType {
    Postgresql,
    Mysql,
    Http,
    OpenaiCompatible,
    /// A Kafka-protocol broker, Redpanda or Kafka (ADR-031).
    Kafka,
}

/// One input parameter of a SQL function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionParam {
    pub name: String,
    pub type_text: String,
}

/// What each type keeps of its own (stored as one JSON document).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ObjectSpec {
    Volume {
        volume_type: VolumeType,
        storage_location: String,
    },
    Function {
        input_params: Vec<FunctionParam>,
        data_type: String,
        routine_definition: String,
    },
    RegisteredModel {
        storage_location: String,
        /// alias -> version number.
        #[serde(default)]
        aliases: BTreeMap<String, i64>,
    },
    StorageCredential {
        kind: CredentialKind,
        role_arn: Option<String>,
        access_key_id: Option<String>,
        read_only: bool,
    },
    ExternalLocation {
        url: String,
        credential_id: Uuid,
        credential_name: String,
        read_only: bool,
    },
    Connection {
        connection_type: ConnectionType,
        options: BTreeMap<String, String>,
    },
    ServiceCredential {
        role_arn: String,
    },
    /// Phase 17 (P17c): a feature spec, a function securable with lookups
    /// and on-demand functions instead of a SQL body (never callable).
    FeatureSpec {
        lookups: Vec<super::feature_spec::FeatureLookup>,
        #[serde(default)]
        functions: Vec<super::feature_spec::OnDemandFeature>,
    },
}

impl ObjectSpec {
    /// The securable type the spec belongs to.
    pub fn kind(&self) -> SecurableKind {
        match self {
            ObjectSpec::Volume { .. } => SecurableKind::Volume,
            ObjectSpec::Function { .. } => SecurableKind::Function,
            ObjectSpec::RegisteredModel { .. } => SecurableKind::RegisteredModel,
            ObjectSpec::StorageCredential { .. } => SecurableKind::StorageCredential,
            ObjectSpec::ExternalLocation { .. } => SecurableKind::ExternalLocation,
            ObjectSpec::Connection { .. } => SecurableKind::Connection,
            ObjectSpec::ServiceCredential { .. } => SecurableKind::ServiceCredential,
            ObjectSpec::FeatureSpec { .. } => SecurableKind::Function,
        }
    }

    /// The storage location of a volume or model, or a location's url.
    pub fn location(&self) -> Option<&str> {
        match self {
            ObjectSpec::Volume {
                storage_location, ..
            }
            | ObjectSpec::RegisteredModel {
                storage_location, ..
            } => Some(storage_location),
            ObjectSpec::ExternalLocation { url, .. } => Some(url),
            _ => None,
        }
    }
}

/// Where an object lives: its schema (with names) or the metastore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    pub metastore_id: Uuid,
    pub catalog_id: Option<Uuid>,
    pub schema_id: Option<Uuid>,
    pub catalog_name: Option<String>,
    pub schema_name: Option<String>,
}

/// One phase-9 securable.
#[derive(Clone, Debug, PartialEq)]
pub struct UcObject {
    pub id: Uuid,
    pub parent: Parent,
    pub name: String,
    pub comment: Option<String>,
    /// The owner tuple's subject (`user:<id>` or `group:<id>#member`).
    pub owner_subject: String,
    pub spec: ObjectSpec,
    pub audit: Audit,
}

impl UcObject {
    pub fn kind(&self) -> SecurableKind {
        self.spec.kind()
    }

    /// `catalog.schema.name` in a schema, else the name.
    pub fn full_name(&self) -> String {
        match (&self.parent.catalog_name, &self.parent.schema_name) {
            (Some(c), Some(s)) => format!("{c}.{s}.{}", self.name),
            _ => self.name.clone(),
        }
    }
}

/// A model version (business-spec securables registered_model: versions
/// are part of the model).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelVersion {
    pub model_id: Uuid,
    pub version: i64,
    pub status: String,
    pub source: String,
    pub storage_location: String,
    pub run_id: Option<String>,
    pub comment: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub created_by: String,
    /// Phase 17: the definition of a version of kind agent (None for a
    /// model's files).
    pub agent: Option<super::agent::AgentConfig>,
}

impl ModelVersion {
    /// `agent` or `model` (openapi ModelVersion.kind).
    pub fn kind(&self) -> &'static str {
        if self.agent.is_some() {
            "agent"
        } else {
            "model"
        }
    }
}

/// A name an object may have (one level, no dots).
pub fn object_name(raw: &str) -> Result<String, DomainError> {
    Ok(Name::parse(raw)?.to_string())
}

impl StorageLayout {
    /// A managed volume's or model's location under its schema, in the
    /// root of its catalog (`root_of`).
    pub fn object_location(
        &self,
        catalog_root: &str,
        parent: &Parent,
        kind: SecurableKind,
        id: Uuid,
    ) -> String {
        let folder = match kind {
            SecurableKind::Volume => "volumes",
            _ => "models",
        };
        let schema = parent.schema_id.unwrap_or_default();
        let root = catalog_root.trim_end_matches('/');
        format!("{root}/{schema}/{folder}/{id}")
    }
}

/// `s3://bucket/prefix/` normalized: s3a folded into s3, one trailing slash.
pub fn normalized_url(url: &str) -> Result<String, DomainError> {
    let (bucket, prefix) = split_s3_url(url)?;
    Ok(format!("s3://{bucket}/{prefix}"))
}

/// Whether two storage urls overlap (one is a prefix of the other).
pub fn overlaps(a: &str, b: &str) -> Result<bool, DomainError> {
    let (a, b) = (normalized_url(a)?, normalized_url(b)?);
    Ok(a.starts_with(&b) || b.starts_with(&a))
}

/// A new external location's url against the managed roots and every
/// other location (CreateExternalLocation.url).
pub fn check_location_url<'a>(
    url: &str,
    managed_roots: &[String],
    others: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<String, DomainError> {
    let normalized = normalized_url(url)?;
    if normalized.matches('/').count() < 4 {
        return Err(DomainError::Invalid(format!(
            "{url} is a whole bucket; an external location needs a prefix"
        )));
    }
    for root in managed_roots {
        if overlaps(&normalized, root)? {
            return Err(DomainError::Invalid(format!(
                "{url} overlaps the metastore's managed storage"
            )));
        }
    }
    for (name, other) in others {
        if overlaps(&normalized, other)? {
            return Err(DomainError::Invalid(format!(
                "{url} overlaps external location {name}"
            )));
        }
    }
    Ok(normalized)
}

/// Connection options without secrets (CreateConnection.options): a name
/// that contains a secret option name (password, api_key, token, secret,
/// ...), in any case, is refused.
pub fn check_options(options: &BTreeMap<String, String>) -> Result<(), DomainError> {
    for key in options.keys() {
        let lower = key.to_ascii_lowercase();
        if SECRET_OPTION_KEYS.iter().any(|s| lower.contains(s)) {
            return Err(DomainError::Invalid(format!(
                "option {key} is a secret: send secret options with putConnectionSecrets, which keeps them in the data plane"
            )));
        }
    }
    Ok(())
}

/// An alias name: one level, not a number (UC aliases).
pub fn alias_name(raw: &str) -> Result<String, DomainError> {
    let name = object_name(raw)?;
    if name.chars().all(|c| c.is_ascii_digit()) {
        return Err(DomainError::Invalid(format!(
            "alias {raw} must not be a number"
        )));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_may_not_overlap() {
        let roots = StorageLayout {
            bucket: "lake".into(),
        }
        .managed_roots();
        let root = &roots[..];
        assert!(check_location_url("s3://ext/raw", root, []).is_ok());
        assert!(check_location_url("s3://ext", root, []).is_err(), "bucket");
        assert!(check_location_url("s3://lake/metastore/x", root, []).is_err());
        assert!(check_location_url("s3://lake/accounts/a/x", root, []).is_err());
        assert!(check_location_url("s3://lake/raw", root, []).is_ok());
        let others = [("raw", "s3://ext/raw/")];
        assert!(check_location_url("s3://ext/raw/2026", root, others).is_err());
        assert!(check_location_url("s3a://ext", root, others).is_err());
        assert!(check_location_url("s3://ext/rawer", root, others).is_ok());
        assert_eq!(
            check_location_url("s3a://ext/curated/", root, others).unwrap(),
            "s3://ext/curated/"
        );
    }

    #[test]
    fn secret_options_and_numeric_aliases_are_refused() {
        let mut o = BTreeMap::new();
        o.insert("host".to_string(), "db".to_string());
        assert!(check_options(&o).is_ok());
        o.insert("Password".to_string(), "x".to_string());
        assert!(check_options(&o).is_err());
        assert!(alias_name("champion").is_ok());
        assert!(alias_name("3").is_err());
    }

    #[test]
    fn specs_round_trip_as_json() {
        let spec = ObjectSpec::Volume {
            volume_type: VolumeType::Managed,
            storage_location: "s3://lake/v".into(),
        };
        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(json["volume_type"], "MANAGED");
        let back: ObjectSpec = serde_json::from_value(json).unwrap();
        assert_eq!(back.kind(), SecurableKind::Volume);
        for k in OBJECT_KINDS {
            assert!(descriptor(k).is_served(), "{}", k.as_str());
        }
    }
}
