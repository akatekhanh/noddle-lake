//! Principal names to tuple subjects. A name that is a group's display name
//! is that group (`group:<id>#member`); any other name is a user. Group names
//! and user names share one namespace in grants, as in Unity Catalog.

use crate::domain::tuple::{group_members, user};
use crate::ports::UnitOfWork;

use super::AppResult;

pub(super) async fn subject(uow: &mut dyn UnitOfWork, principal: &str) -> AppResult<String> {
    Ok(match uow.groups().id_by_name(principal).await? {
        Some(group) => group_members(group),
        None => user(principal),
    })
}

/// Whether `principal` is `owner` itself or a member of the group named `owner`.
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
