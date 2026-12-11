//! Securable names as validated value objects.

use std::fmt;

use super::DomainError;

/// One level of a three-level name (catalog, schema or table).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub const MAX_LEN: usize = 255;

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

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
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

fn split<const N: usize>(raw: &str) -> Result<[Name; N], DomainError> {
    let wrong_count = || DomainError::InvalidName(raw.to_string(), "wrong number of name parts");
    let names: Vec<Name> = raw.split('.').map(Name::parse).collect::<Result<_, _>>()?;
    names.try_into().map_err(|_| wrong_count())
}

/// `catalog.schema`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaFullName {
    pub catalog: Name,
    pub schema: Name,
}

impl SchemaFullName {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let [catalog, schema] = split::<2>(raw)?;
        Ok(SchemaFullName { catalog, schema })
    }
}

/// `catalog.schema.table`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableFullName {
    pub catalog: Name,
    pub schema: Name,
    pub table: Name,
}

impl TableFullName {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let [catalog, schema, table] = split::<3>(raw)?;
        Ok(TableFullName {
            catalog,
            schema,
            table,
        })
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
        ] {
            assert!(PrincipalName::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn full_names_split_into_levels() {
        let t = TableFullName::parse("c.s.t").unwrap();
        assert_eq!(
            (t.catalog.as_str(), t.schema.as_str(), t.table.as_str()),
            ("c", "s", "t")
        );
        assert!(TableFullName::parse("c.s").is_err());
        assert!(SchemaFullName::parse("c.s.t").is_err());
    }
}
