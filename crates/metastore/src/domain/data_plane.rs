//! Data planes as the control plane sees them: the deployment mode (ADR-002,
//! per process and per account since ADR-024), the registered planes and
//! their agent identities (business-spec tenancy.data_planes, R-11), and the
//! agents connected over the agent stream (agent.proto). Health only -
//! never table data or job SQL (offerings.hybrid.may_leave).

use chrono::{DateTime, Utc};
use uuid::Uuid;

use lake_kernel::domain::DomainError;

/// Where the planes run (business-spec tenancy.modes). A process has one
/// (LAKE_DEPLOYMENT_MODE, default saas) and so does every account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentMode {
    Saas,
    Hybrid,
    Byoc,
}

impl DeploymentMode {
    /// The business-spec offering id.
    pub fn as_str(self) -> &'static str {
        match self {
            DeploymentMode::Saas => "saas",
            DeploymentMode::Hybrid => "hybrid",
            DeploymentMode::Byoc => "byoc",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "saas" => Ok(DeploymentMode::Saas),
            "hybrid" => Ok(DeploymentMode::Hybrid),
            "byoc" => Ok(DeploymentMode::Byoc),
            other => Err(DomainError::Invalid(format!(
                "deployment_mode must be saas, hybrid or byoc (got {other:?})"
            ))),
        }
    }

    /// Whether workspaces of an account in this mode run on the platform's
    /// managed plane (saas, and byoc inside its own deployment).
    pub fn uses_managed_plane(self) -> bool {
        self != DeploymentMode::Hybrid
    }
}

/// business-spec tenancy.data_planes kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaneKind {
    /// The platform's own plane, shared by saas accounts (no account).
    Managed,
    /// A hybrid account's plane in the customer's cloud account.
    Customer,
}

impl PlaneKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaneKind::Managed => "managed",
            PlaneKind::Customer => "customer",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "managed" => Ok(PlaneKind::Managed),
            "customer" => Ok(PlaneKind::Customer),
            other => Err(DomainError::Invalid(format!(
                "unknown data plane kind {other:?}"
            ))),
        }
    }
}

/// One registered agent identity (the CN of its client certificate).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaneAgent {
    pub identity: String,
    pub added_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

impl PlaneAgent {
    pub fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }
}

/// A registered data plane and its agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPlane {
    pub id: Uuid,
    /// None for the managed plane.
    pub account_id: Option<Uuid>,
    pub name: String,
    pub kind: PlaneKind,
    pub agents: Vec<PlaneAgent>,
    /// Where this plane's gateways answer; None = the platform default.
    pub urls: PlaneUrls,
}

/// Base URLs of a plane's query gateway and AI gateway (openapi DataPlane
/// gateway_url, ai_gateway_url); None = the platform default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaneUrls {
    pub gateway_url: Option<String>,
    pub ai_gateway_url: Option<String>,
}

impl PlaneUrls {
    /// Both URLs, when set, are http(s) base URLs without spaces.
    pub fn validated(self) -> Result<Self, DomainError> {
        for url in [&self.gateway_url, &self.ai_gateway_url]
            .into_iter()
            .flatten()
        {
            let ok = (url.starts_with("http://") || url.starts_with("https://"))
                && url.len() <= 2048
                && !url.chars().any(char::is_whitespace);
            if !ok {
                return Err(DomainError::Invalid(format!(
                    "gateway URL {url:?} must be an http(s) URL"
                )));
            }
        }
        Ok(self)
    }
}

/// Where an admitted agent works: its plane, and the account the plane
/// belongs to (None: the managed plane, serving every saas account).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    pub data_plane_id: Uuid,
    pub account_id: Option<Uuid>,
}

/// Why an agent may not open a stream (agent.proto refusal codes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not registered on any plane, or revoked: PERMISSION_DENIED.
    NotRegistered,
    /// Another stream with this identity is open: ALREADY_EXISTS.
    Duplicate,
}

/// The managed plane's id (one per platform).
pub fn managed_plane_id() -> Uuid {
    Uuid::new_v5(&Uuid::NAMESPACE_URL, b"noddle-lake:data-plane:managed")
}

/// Agent identities are certificate CNs: 1 to 64 letters, digits, `.`,
/// `_` or `-`.
pub fn validate_identity(identity: &str) -> Result<(), DomainError> {
    let ok = (1..=64).contains(&identity.len())
        && identity
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "agent identity {identity:?} must be 1 to 64 letters, digits, '.', '_' or '-'"
        )))
    }
}

/// Plane names: 1 to 63 letters, digits, `_` or `-`; unique in the account.
pub fn validate_plane_name(name: &str) -> Result<(), DomainError> {
    let ok = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "data plane name {name:?} must be 1 to 63 letters, digits, '_' or '-'"
        )))
    }
}

/// One open agent stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectedAgent {
    /// CN of the agent's verified client certificate.
    pub agent_id: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: DateTime<Utc>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub free_slots: u32,
    /// Jobs granted to this stream and not finished yet.
    pub running_jobs: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_names_parse() {
        for m in [
            DeploymentMode::Saas,
            DeploymentMode::Hybrid,
            DeploymentMode::Byoc,
        ] {
            assert_eq!(DeploymentMode::parse(m.as_str()).unwrap(), m);
        }
        assert!(DeploymentMode::parse("cloud").is_err());
        assert!(validate_identity("agent-1").is_ok());
        assert!(validate_identity("a b").is_err());
        assert!(validate_identity("").is_err());
        assert!(validate_plane_name("plane-1").is_ok());
        assert!(validate_plane_name("plane/1").is_err());
        assert!(!managed_plane_id().is_nil());
        let urls = |g: &str| PlaneUrls {
            gateway_url: Some(g.into()),
            ai_gateway_url: None,
        };
        assert!(urls("https://gw.example.invalid").validated().is_ok());
        assert!(urls("ftp://gw").validated().is_err());
        assert!(urls("http://a b").validated().is_err());
    }
}
