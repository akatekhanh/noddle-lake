//! Principal names to tuple subjects. A name that is a group's display name
//! is that group (`group:<id>#member`); any other name is a user. Group names
//! and user names share one namespace in grants, as in Unity Catalog.
//!
//! The subject is resolved once, when a row is written, and stored with the
//! row (migration 0007); revokes and ownership transfers delete exactly the
//! stored subject's tuple, so a group created later under the same name
//! cannot leave the old tuple behind (security review 2026-12-11, finding 5).

use uuid::Uuid;

use crate::domain::AuthzKind;
use crate::domain::tuple::{group_members, user};
use crate::ports::{StoredSubject, UnitOfWork};

use super::AppResult;

/// The subject a new row for `principal` is written with.
pub(super) async fn subject(uow: &mut dyn UnitOfWork, principal: &str) -> AppResult<String> {
    Ok(match uow.groups().id_by_name(principal).await? {
        Some(group) => group_members(group),
        None => user(principal),
    })
}

/// The subject a removed row's tuple was written with: the stored one, or
/// (for a row from before migration 0007 that the startup backfill has not
/// reached) the name resolved now, as before.
pub(super) async fn of_row(
    uow: &mut dyn UnitOfWork,
    principal: &str,
    stored: StoredSubject,
) -> AppResult<String> {
    match stored.0 {
        Some(subject) => Ok(subject),
        None => subject(uow, principal).await,
    }
}

/// The group a `group:<id>#member` subject names.
fn group_of(subject: &str) -> Option<Uuid> {
    let id = subject
        .strip_prefix(AuthzKind::Group.as_str())?
        .strip_prefix(':')?
        .strip_suffix("#member")?;
    Uuid::parse_str(id).ok()
}

/// Whether `principal` is the owner whose tuple subject is `owner_subject`:
/// that user itself, or a member of that group. Compared by subject, never
/// by display name, so a user named like the owning group is not its owner.
pub(super) async fn holds(
    uow: &mut dyn UnitOfWork,
    principal: &str,
    owner_subject: &str,
) -> AppResult<bool> {
    if owner_subject == user(principal) {
        return Ok(true);
    }
    match group_of(owner_subject) {
        Some(group) => uow.groups().is_member(principal, group).await,
        None => Ok(false),
    }
}

/// Whether `principal` is `owner` itself or a member of the group named
/// `owner`. Describes access (getEffectivePermissions sources); decisions
/// compare subjects with `holds`.
pub(super) async fn is_or_in(
    uow: &mut dyn UnitOfWork,
    principal: &str,
    owner: &str,
) -> AppResult<bool> {
    if principal == owner {
        return Ok(true);
    }
    match uow.groups().id_by_name(owner).await? {
        Some(group) => uow.groups().is_member(principal, group).await,
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_subjects_parse_and_user_subjects_do_not() {
        let id = Uuid::from_u128(7);
        assert_eq!(group_of(&group_members(id)), Some(id));
        assert_eq!(group_of(&user("alice")), None);
        assert_eq!(group_of("group:not-a-uuid#member"), None);
    }
}
