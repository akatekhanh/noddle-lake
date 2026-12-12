//! Account-level groups, provisioned through the SCIM subset (business-spec
//! identity). Membership rows and `user:<id> member group:<id>` tuples commit
//! together; tokens never carry membership (AC-PERM-09).

use std::collections::BTreeSet;
use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use crate::domain::group::validate_group_name;
use crate::domain::{Group, GroupChange, MembershipDiff};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

#[derive(Clone)]
pub struct GroupService {
    core: Arc<Core>,
}

fn member_tuple(group: Uuid, principal: &str) -> RelationTuple {
    RelationTuple::new(user(principal), "member", object(AuthzKind::Group, group))
}

fn diff_ops(group: Uuid, diff: &MembershipDiff) -> Vec<TupleOp> {
    let removed = diff
        .removed
        .iter()
        .map(|m| TupleOp::Delete(member_tuple(group, m)));
    let added = diff
        .added
        .iter()
        .map(|m| TupleOp::Write(member_tuple(group, m)));
    removed.chain(added).collect()
}

/// A group cannot take the name of a user who holds a grant, an ACL level,
/// a workspace role or an ownership: grants name principals by display name,
/// and a later grant or revoke under that name would be ambiguous
/// (security review 2026-12-11, finding 5).
async fn refuse_user_name(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<()> {
    if !uow.groups().held_by_user(name).await? {
        return Ok(());
    }
    Err(AppError::invalid(format!(
        "INVALID_PARAMETER_VALUE: {name:?} is a user that holds grants or ownership; a group cannot take that name"
    )))
}

async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<Group> {
    let missing = || AppError::not_found(Missing::Group, id);
    let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
    uow.groups().get(uuid).await?.ok_or_else(missing)
}

impl GroupService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        GroupService { core }
    }

    /// Every group of the account (SCIM filter `displayName eq "..."` narrows it).
    pub async fn list(&self, p: &Principal, display_name: Option<&str>) -> AppResult<Vec<Group>> {
        self.core.guard("listGroups", p).await?.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        uow.groups().list(display_name).await
    }

    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<Group> {
        self.core.guard("getGroup", p).await?.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        load(uow.as_mut(), id).await
    }

    pub async fn create(
        &self,
        p: &Principal,
        display_name: &str,
        members: Vec<String>,
    ) -> AppResult<Group> {
        let g = self.core.guard("createGroup", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut group = Group {
            id: self.core.new_id(),
            display_name: validate_group_name(display_name)?,
            members: BTreeSet::new(),
            created_at: self.core.now(),
        };
        let diff = group.apply(&[GroupChange::AddMembers(members)])?;
        let mut uow = self.core.begin(p.tenant).await?;
        refuse_user_name(uow.as_mut(), &group.display_name).await?;
        uow.groups().insert(&group).await?;
        uow.groups().save(&group, &diff).await?;
        let mut ops = diff_ops(group.id, &diff);
        ops.extend(super::identity::link_group(uow.as_mut(), p, group.id).await?);
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(group)
    }

    /// SCIM PatchOp, applied in order; the next request sees the new membership.
    pub async fn patch(
        &self,
        p: &Principal,
        id: &str,
        changes: Vec<GroupChange>,
    ) -> AppResult<Group> {
        let g = self.core.guard("patchGroup", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut group = load(uow.as_mut(), id).await?;
        let before = group.display_name.clone();
        let diff = group.apply(&changes)?;
        if group.display_name != before {
            refuse_user_name(uow.as_mut(), &group.display_name).await?;
        }
        uow.groups().save(&group, &diff).await?;
        uow.outbox().enqueue(&diff_ops(group.id, &diff)).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(group)
    }

    /// Deleting a group removes its membership; grants made to it stay as
    /// rows but no longer reach anyone.
    pub async fn delete(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteGroup", p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let group = load(uow.as_mut(), id).await?;
        let diff = MembershipDiff {
            added: vec![],
            removed: group.members.iter().cloned().collect(),
        };
        let mut ops = diff_ops(group.id, &diff);
        ops.extend(super::identity::unlink_group(uow.as_mut(), p, group.id).await?);
        uow.groups().delete(group.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }
}
