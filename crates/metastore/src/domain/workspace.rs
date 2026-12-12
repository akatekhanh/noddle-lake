//! Workspaces of the account (business-spec admin_scopes.workspace).

use chrono::{DateTime, Utc};
use lake_kernel::domain::DomainError;
use uuid::Uuid;

/// A workspace of the account. Principals act only in workspaces they are a
/// MEMBER of; the calling workspace travels in the token.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    /// Platform-unique DNS label of the workspace host
    /// `<deployment_name>.<domain>` (architecture.yaml#web_app.hosts); set
    /// at creation, never changed.
    pub deployment_name: String,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    /// The data plane its jobs run on (business-spec tenancy.data_planes);
    /// None for a hybrid account's default workspace before its first plane.
    pub data_plane_id: Option<Uuid>,
}

impl Workspace {
    /// Name of the account's default workspace, where tokens without a
    /// workspace act (every principal is a member of it).
    pub const DEFAULT_NAME: &'static str = "default";
}

/// A workspace's deployment name: a DNS label of 3 to 40 lowercase letters,
/// digits and hyphens (no hyphen first or last) that is not one of the
/// reserved first labels of the console hosts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentName(String);

impl DeploymentName {
    /// First labels the console hosts use themselves (web_app.hosts.rules).
    pub const RESERVED: [&'static str; 7] =
        ["platform", "admin", "www", "api", "auth", "static", "docs"];
    const MIN_LEN: usize = 3;
    const MAX_LEN: usize = 40;
    /// The default keeps this much of the workspace name.
    const PREFIX_LEN: usize = 32;
    const SUFFIX_LEN: usize = 6;
    const ALPHABET: &'static [u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";

    /// A requested deployment name (createWorkspace `deployment_name`).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let label_ok = (Self::MIN_LEN..=Self::MAX_LEN).contains(&raw.len())
            && raw
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !raw.starts_with('-')
            && !raw.ends_with('-');
        if !label_ok {
            return Err(DomainError::Invalid(format!(
                "deployment_name {raw:?} must be 3 to 40 lowercase letters, digits or hyphens, \
                 not starting or ending with a hyphen"
            )));
        }
        if Self::RESERVED.contains(&raw) {
            return Err(DomainError::Invalid(format!(
                "deployment_name {raw:?} is reserved"
            )));
        }
        Ok(DeploymentName(raw.to_string()))
    }

    /// The default for workspace `name`: lowercased, `_` (and any other
    /// character a DNS label cannot hold) as `-`, cut to 32, then `-` and
    /// six lowercase letters or digits taken from `random`.
    pub fn default_for(name: &str, random: &[u8]) -> Self {
        let mapped: String = name
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() || c.is_ascii_digit() {
                    c
                } else {
                    '-'
                }
            })
            .take(Self::PREFIX_LEN)
            .collect();
        let prefix = mapped.trim_matches('-');
        let prefix = if prefix.is_empty() { "ws" } else { prefix };
        let suffix: String = (0..Self::SUFFIX_LEN)
            .map(|i| {
                let b = random.get(i).copied().unwrap_or(0);
                char::from(Self::ALPHABET[usize::from(b) % Self::ALPHABET.len()])
            })
            .collect();
        DeploymentName(format!("{prefix}-{suffix}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_dns_labels_only() {
        for ok in ["abc", "analytics-x7k2qp", "a1-b2", &"a".repeat(40)] {
            assert!(DeploymentName::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "ab",
            &"a".repeat(41),
            "-abc",
            "abc-",
            "Abc",
            "a_b",
            "a.b",
            "a b",
            "",
        ] {
            assert!(DeploymentName::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parse_refuses_reserved_labels() {
        for reserved in DeploymentName::RESERVED {
            let err = DeploymentName::parse(reserved).unwrap_err().to_string();
            assert!(err.contains("reserved"), "{err}");
        }
    }

    #[test]
    fn default_follows_the_rule_and_is_a_valid_label() {
        let random = [0u8, 1, 25, 26, 35, 36];
        let d = DeploymentName::default_for("Sales_EU", &random);
        assert_eq!(d.as_str(), "sales-eu-abz09a");
        let long = DeploymentName::default_for(&"x".repeat(80), &random);
        assert_eq!(long.as_str().len(), 32 + 7);
        assert!(DeploymentName::parse(long.as_str()).is_ok());
        let odd = DeploymentName::default_for("_ Café.2 _", &random);
        assert!(DeploymentName::parse(odd.as_str()).is_ok(), "{odd:?}");
        let empty = DeploymentName::default_for("___", &random);
        assert_eq!(empty.as_str(), "ws-abz09a");
        let short = DeploymentName::default_for("a", &random);
        assert!(DeploymentName::parse(short.as_str()).is_ok());
    }

    #[test]
    fn default_is_never_reserved() {
        let d = DeploymentName::default_for("admin", &[7; 6]);
        assert!(DeploymentName::parse(d.as_str()).is_ok());
    }
}
