//! Account-level groups, provisioned through the SCIM subset (business-spec
//! identity). Membership rows and `user:<id> member group:<id>` tuples commit
//! together; tokens never carry membership (AC-PERM-09).

use std::collections::BTreeSet;
use std::sync::Arc;

use uuid::Uuid;

use super::{AppError, AppResult, Core, Missing};
use crate::domain::group::validate_group_name;
use crate::domain::tuple::{object, user};
use crate::domain::{
    AuthzKind, Group, GroupChange, MembershipDiff, Principal, RelationTuple, TupleOp,
};
use crate::ports::UnitOfWork;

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
        uow.groups().insert(&group).await?;
        uow.groups().save(&group, &diff).await?;
        uow.outbox().enqueue(&diff_ops(group.id, &diff)).await?;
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
        let diff = group.apply(&changes)?;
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
        uow.groups().delete(group.id).await?;
        uow.outbox().enqueue(&diff_ops(group.id, &diff)).await?;
        self.core.commit(uow, p.tenant).await
    }
}
