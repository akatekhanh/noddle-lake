//! Access-control list shapes every context shares: a stored grant, a UC
//! PermissionsChange and a UC PrivilegeAssignment. The levels they carry
//! (privileges, job ACL levels, instance ACL levels) belong to their context.

use std::collections::BTreeMap;

use super::{DomainError, PrincipalName};

/// One stored grant: principal holds privilege (name) on a securable.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Grant {
    pub principal: String,
    pub privilege: String,
}

/// UC PermissionsChange, parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionsChange<P> {
    pub principal: String,
    pub add: Vec<P>,
    pub remove: Vec<P>,
}

impl<L> PermissionsChange<L> {
    /// Validate the principal, then parse every added and removed level
    /// with `level` (400 INVALID_PARAMETER_VALUE on failure).
    pub fn parse_with(
        principal: &str,
        add: &[String],
        remove: &[String],
        level: impl Fn(&str) -> Result<L, DomainError>,
    ) -> Result<Self, DomainError> {
        let principal = PrincipalName::parse(principal)?.into_string();
        let parse =
            |v: &[String]| -> Result<Vec<L>, DomainError> { v.iter().map(|s| level(s)).collect() };
        Ok(PermissionsChange {
            principal,
            add: parse(add)?,
            remove: parse(remove)?,
        })
    }
}

/// UC PrivilegeAssignment: a principal and every privilege it holds directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivilegeAssignment {
    pub principal: String,
    pub privileges: Vec<String>,
}

/// Group grants by principal, principals and privileges sorted.
pub fn assignments(grants: impl IntoIterator<Item = Grant>) -> Vec<PrivilegeAssignment> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for g in grants {
        by.entry(g.principal).or_default().push(g.privilege);
    }
    by.into_iter()
        .map(|(principal, mut privileges)| {
            privileges.sort();
            privileges.dedup();
            PrivilegeAssignment {
                principal,
                privileges,
            }
        })
        .collect()
}
