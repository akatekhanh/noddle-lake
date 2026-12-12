//! Names as validated value objects: one level of a securable name, and
//! the principal names grants, ACLs, members and owners carry.

use std::fmt;

use super::DomainError;

/// One level of a three-level name (catalog, schema or table).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub const MAX_LEN: usize = 255;

    /// A valid level: 1 to 255 characters, no '.', '/' or control characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let err = |why| Err(DomainError::InvalidName(raw.to_string(), why));
        if raw.is_empty() {
            return err("must not be empty");
        }
        if raw.chars().count() > Self::MAX_LEN {
            return err("longer than 255 characters");
        }
        if raw.trim() != raw {
            return err("leading or trailing whitespace");
        }
        if raw.chars().any(|c| c == '.' || c == '/' || c.is_control()) {
            return err("must not contain '.', '/' or control characters");
        }
        Ok(Name(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A principal as grants, ACLs, members and owners name it: a user name
/// (an email under SCIM and OIDC) or a group's display name.
///
/// One strict rule everywhere a name can become a tuple subject, so nothing
/// the authorization store would refuse is ever committed (security review
/// 2026-12-11, finding 4). It follows OpenFGA's id syntax: at most 255
/// characters, no whitespace or control characters, and none of `:` (type
/// separator), `#` (userset separator) or `*` (wildcard). `@` and `.` are
/// allowed, because user names are emails; development tokens still split
/// `<name>@<workspace>` at the first `@`, so they cannot carry one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PrincipalName(String);

impl PrincipalName {
    pub const MAX_LEN: usize = 255;
    pub const FORBIDDEN: [char; 3] = [':', '#', '*'];

    /// A principal a grant, ACL, membership or ownership may name: any
    /// valid name but the reserved `system` (business-spec identity).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if super::principal::is_reserved_principal(raw) {
            return Err(DomainError::InvalidName(
                raw.to_string(),
                "the principal name system is reserved for the platform's own jobs",
            ));
        }
        Self::parse_any(raw)
    }

    /// Any valid name, the reserved `system` included: for questions about
    /// a principal (getEffectivePermissions), never for what is written.
    pub fn parse_any(raw: &str) -> Result<Self, DomainError> {
        let err = |why| Err(DomainError::InvalidName(raw.to_string(), why));
        if raw.is_empty() {
            return err("a principal name must not be empty");
        }
        if raw.chars().count() > Self::MAX_LEN {
            return err("a principal name is at most 255 characters");
        }
        if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return err("a principal name has no whitespace or control characters");
        }
        if raw.chars().any(|c| Self::FORBIDDEN.contains(&c)) {
            return err("a principal name must not contain ':', '#' or '*'");
        }
        Ok(PrincipalName(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for PrincipalName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated() {
        assert!(Name::parse("sales_2026").is_ok());
        assert!(Name::parse("").is_err());
        assert!(Name::parse("a.b").is_err());
        assert!(Name::parse(" a").is_err());
        assert!(Name::parse(&"x".repeat(256)).is_err());
    }

    #[test]
    fn principal_names_follow_the_tuple_id_syntax() {
        for ok in ["alice", "alice@example.com", "data-eng_2", "a.b"] {
            assert!(PrincipalName::parse(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "a b",
            " a",
            "*",
            "a:b",
            "a#member",
            "tab\t",
            &"x".repeat(256),
            "system",
        ] {
            assert!(PrincipalName::parse(bad).is_err(), "{bad:?}");
        }
        assert!(PrincipalName::parse_any("system").is_ok());
    }
}
