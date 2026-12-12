//! Account-level groups (business-spec identity: provisioned by SCIM, the
//! membership source of truth). Membership is read at check time, never from
//! token claims (P-AUTHZ-03).

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use lake_kernel::domain::{DomainError, Name, PrincipalName};

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: Uuid,
    pub display_name: String,
    /// Member principal names (users), sorted.
    pub members: BTreeSet<String>,
    pub created_at: DateTime<Utc>,
}

/// One change of a SCIM PatchOp, already decoded from the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupChange {
    AddMembers(Vec<String>),
    RemoveMembers(Vec<String>),
    ReplaceMembers(Vec<String>),
    Rename(String),
}

/// Members added and removed by a patch, so their tuples can follow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MembershipDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// Group names follow the securable name rules, so a name in a grant is
/// unambiguous, and the principal rule, so a grant can name the group.
pub fn validate_group_name(raw: &str) -> Result<String, DomainError> {
    Name::parse(raw)?;
    Ok(PrincipalName::parse(raw)?.into_string())
}

fn validate_member(raw: &str) -> Result<String, DomainError> {
    PrincipalName::parse(raw)
        .map(PrincipalName::into_string)
        .map_err(|_| DomainError::Invalid(format!("invalid member {raw:?}")))
}

impl Group {
    /// Apply changes in order; returns the net membership difference.
    pub fn apply(&mut self, changes: &[GroupChange]) -> Result<MembershipDiff, DomainError> {
        let before = self.members.clone();
        for change in changes {
            self.apply_one(change)?;
        }
        Ok(MembershipDiff {
            added: self.members.difference(&before).cloned().collect(),
            removed: before.difference(&self.members).cloned().collect(),
        })
    }

    fn apply_one(&mut self, change: &GroupChange) -> Result<(), DomainError> {
        match change {
            GroupChange::AddMembers(names) => {
                for n in names {
                    self.members.insert(validate_member(n)?);
                }
            }
            GroupChange::RemoveMembers(names) => {
                for n in names {
                    self.members.remove(n);
                }
            }
            GroupChange::ReplaceMembers(names) => {
                let mut next = BTreeSet::new();
                for n in names {
                    next.insert(validate_member(n)?);
                }
                self.members = next;
            }
            GroupChange::Rename(name) => self.display_name = validate_group_name(name)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group() -> Group {
        Group {
            id: Uuid::nil(),
            display_name: "eng".into(),
            members: ["alice".to_string()].into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn patch_reports_the_net_difference() {
        let mut g = group();
        let diff = g
            .apply(&[
                GroupChange::AddMembers(vec!["bob".into(), "carol".into()]),
                GroupChange::RemoveMembers(vec!["alice".into(), "carol".into()]),
            ])
            .unwrap();
        assert_eq!(diff.added, vec!["bob"]);
        assert_eq!(diff.removed, vec!["alice"]);
        let diff = g
            .apply(&[GroupChange::ReplaceMembers(vec!["dan".into()])])
            .unwrap();
        assert_eq!(
            (diff.added, diff.removed),
            (vec!["dan".into()], vec!["bob".into()])
        );
    }

    #[test]
    fn invalid_names_are_refused() {
        let mut g = group();
        assert!(g.apply(&[GroupChange::Rename("a.b".into())]).is_err());
        assert!(g.apply(&[GroupChange::Rename("data eng".into())]).is_err());
        assert!(
            g.apply(&[GroupChange::AddMembers(vec!["*".into()])])
                .is_err()
        );
        assert!(
            g.apply(&[GroupChange::AddMembers(vec![String::new()])])
                .is_err()
        );
    }
}
