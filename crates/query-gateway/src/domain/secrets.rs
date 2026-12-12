//! Secret values in the data plane (business-spec workspace_objects
//! secret_scope, P-BOUNDARY-01): where a value lives and what a key and a
//! value may be. The control plane keeps scope names, key names and ACLs;
//! the values stay here. Pure.

use uuid::Uuid;

/// Longest value accepted (the Databricks limit, 128 KiB).
pub const MAX_VALUE_BYTES: usize = 128 * 1024;
/// Longest key name.
pub const MAX_KEY_LEN: usize = 128;
/// Most secret options one connection keeps (putConnectionSecrets).
pub const MAX_CONNECTION_OPTIONS: usize = 32;

/// The group a secret belongs to. Each maps to its own directory (or
/// partition) of the store, so names never collide across groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Namespace {
    /// A secret scope's secrets (putSecret, deleteSecret).
    Scope(Uuid),
    /// A catalog connection's secret options (`api_key`, `password`):
    /// read by the AI gateway for provider keys (ADR-026) and by jobs.
    Connection(Uuid),
}

impl Namespace {
    /// The namespace's stable name: `scope-<id>` or `connection-<id>`.
    pub fn name(&self) -> String {
        match self {
            Namespace::Scope(id) => format!("scope-{id}"),
            Namespace::Connection(id) => format!("connection-{id}"),
        }
    }

    /// The namespace a stable name names; None for anything else (so a
    /// name from elsewhere can never point outside the store).
    pub fn parse(name: &str) -> Option<Self> {
        let (kind, id) = name.split_once('-')?;
        let id = Uuid::parse_str(id).ok()?;
        if name != format!("{kind}-{id}") {
            return None;
        }
        match kind {
            "scope" => Some(Namespace::Scope(id)),
            "connection" => Some(Namespace::Connection(id)),
            _ => None,
        }
    }
}

/// Whose data key seals a value (ADR-039, envelope encryption): an
/// account's, so destroying that one key makes every value of the account
/// unreadable, backups included (crypto-shredding); or the data plane's
/// own, for tokens that carry no account (the bootstrap account).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyOwner {
    Account(Uuid),
    Plane,
}

impl KeyOwner {
    /// The owner of a token's writes: its account, or the plane's key.
    pub fn of(account: Option<Uuid>) -> Self {
        account.map_or(KeyOwner::Plane, KeyOwner::Account)
    }

    /// The owner's stable name: `account-<id>` or `plane`.
    pub fn name(&self) -> String {
        match self {
            KeyOwner::Account(id) => format!("account-{id}"),
            KeyOwner::Plane => "plane".into(),
        }
    }

    /// The owner a stable name names; None for anything else (so a name
    /// read from a file can never point outside the key ring).
    pub fn parse(name: &str) -> Option<Self> {
        if name == "plane" {
            return Some(KeyOwner::Plane);
        }
        let id = Uuid::parse_str(name.strip_prefix("account-")?).ok()?;
        (name == format!("account-{id}")).then_some(KeyOwner::Account(id))
    }
}

/// One write of a value: whose data key seals it and when (epoch ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub owner: KeyOwner,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SecretRuleError {
    #[error(
        "INVALID_PARAMETER_VALUE: a secret key is 1 to 128 letters, digits, '_', '-' or '.', and not only dots"
    )]
    BadKey,
    #[error("INVALID_PARAMETER_VALUE: a secret value is at most 128 KiB")]
    TooLarge,
    #[error("INVALID_PARAMETER_VALUE: a connection keeps at most 32 secret options")]
    TooMany,
}

/// `[A-Za-z0-9_.-]{1,128}`, not made of dots only (so it can name a file).
pub fn check_key(key: &str) -> Result<(), SecretRuleError> {
    let chars_ok = key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let ok =
        !key.is_empty() && key.len() <= MAX_KEY_LEN && chars_ok && !key.chars().all(|c| c == '.');
    if ok {
        return Ok(());
    }
    Err(SecretRuleError::BadKey)
}

pub fn check_value(value: &str) -> Result<(), SecretRuleError> {
    if value.len() <= MAX_VALUE_BYTES {
        return Ok(());
    }
    Err(SecretRuleError::TooLarge)
}

/// A connection's secret options (putConnectionSecrets): at most
/// MAX_CONNECTION_OPTIONS, each a valid key with a valid value.
pub fn check_options<'a>(
    options: impl ExactSizeIterator<Item = (&'a String, &'a String)>,
) -> Result<(), SecretRuleError> {
    if options.len() > MAX_CONNECTION_OPTIONS {
        return Err(SecretRuleError::TooMany);
    }
    for (key, value) in options {
        check_key(key)?;
        check_value(value)?;
    }
    Ok(())
}

/// The additional data a value's ciphertext is bound to, so a sealed value
/// cannot be moved to another key or namespace.
pub fn binding(namespace: &Namespace, key: &str) -> String {
    format!("{}/{key}", namespace.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_scope_name_rule() {
        for ok in ["api_key", "db.password", "A-1", "x"] {
            assert!(check_key(ok).is_ok(), "{ok}");
        }
        let long = "k".repeat(129);
        for bad in ["", ".", "..", "a/b", "a b", "ключ", long.as_str()] {
            assert_eq!(check_key(bad), Err(SecretRuleError::BadKey), "{bad}");
        }
    }

    #[test]
    fn namespaces_parse_from_their_names_only() {
        let id = Uuid::new_v4();
        for ns in [Namespace::Scope(id), Namespace::Connection(id)] {
            assert_eq!(Namespace::parse(&ns.name()), Some(ns));
        }
        let upper = format!("scope-{}", id.to_string().to_uppercase());
        for bad in [
            "scope-".to_string(),
            "scope-..".to_string(),
            format!("other-{id}"),
            format!("scope-{id}/.."),
            upper,
            format!("../scope-{id}"),
        ] {
            assert_eq!(Namespace::parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn key_owners_parse_from_their_names_only() {
        let id = Uuid::new_v4();
        for owner in [KeyOwner::Account(id), KeyOwner::Plane] {
            assert_eq!(KeyOwner::parse(&owner.name()), Some(owner));
        }
        assert_eq!(KeyOwner::of(None), KeyOwner::Plane);
        assert_eq!(KeyOwner::of(Some(id)), KeyOwner::Account(id));
        let upper = format!("account-{}", id.to_string().to_uppercase());
        for bad in ["", "account-", "../plane", "planes", upper.as_str()] {
            assert_eq!(KeyOwner::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn connection_options_are_counted_and_checked() {
        let mut o = std::collections::BTreeMap::new();
        o.insert("api_key".to_string(), "sk".to_string());
        assert!(check_options(o.iter()).is_ok());
        o.insert("a/b".to_string(), "x".to_string());
        assert_eq!(check_options(o.iter()), Err(SecretRuleError::BadKey));
        let many: std::collections::BTreeMap<String, String> = (0..33)
            .map(|i| (format!("k{i}"), "v".to_string()))
            .collect();
        assert_eq!(check_options(many.iter()), Err(SecretRuleError::TooMany));
    }

    #[test]
    fn values_are_capped_and_bound_to_their_place() {
        assert!(check_value(&"v".repeat(MAX_VALUE_BYTES)).is_ok());
        assert!(check_value(&"v".repeat(MAX_VALUE_BYTES + 1)).is_err());
        let id = Uuid::nil();
        assert_eq!(binding(&Namespace::Scope(id), "k"), format!("scope-{id}/k"));
        assert_ne!(
            binding(&Namespace::Scope(id), "k"),
            binding(&Namespace::Connection(id), "k")
        );
    }
}
