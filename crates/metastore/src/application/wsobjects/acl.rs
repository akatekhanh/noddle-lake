//! GET/PUT/PATCH /1.0/lake/permissions/{object_type}/{object_id} and the
//! permission-levels listing (business-spec permissions_api; AC-PERM-10).

use std::collections::BTreeMap;

use uuid::Uuid;

use super::{WorkspaceObjectService, ai_acl};
use crate::application::dashboards;
use crate::application::identity::principal_type;
use crate::application::qa_spaces;
use crate::domain::identity::ObjectAclRow;
use crate::domain::wsobjects::{LevelDoc, ObjectType, grant_relation};
use crate::ports::UnitOfWork;
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::{AppError, AppResult, Guard, Missing, Question, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{
    AuthzKind, Principal, PrincipalName, PrivilegeAssignment, RelationTuple, TupleOp,
};

/// One level a principal holds, direct or inherited (with its source).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AclLevel {
    pub level: String,
    pub inherited: bool,
    pub inherited_from: Vec<String>,
}

/// A principal's entry of an object's ACL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AclEntry {
    pub principal: String,
    pub principal_type: &'static str,
    pub levels: Vec<AclLevel>,
}

/// openapi ObjectPermissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectPermissions {
    pub object_type: String,
    pub object_id: String,
    pub entries: Vec<AclEntry>,
}

/// The name of the workspace admins in an ACL (business-spec system_groups).
pub const ADMINS: &str = "admins";
/// `inherited_from` of the workspace admins' entry.
pub const FROM_ADMINS: &str = "workspace-admins";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Replace,
    Add,
}

fn served(raw: &str) -> AppResult<ObjectType> {
    let t = ObjectType::parse(raw)?;
    if t.levels().is_empty() {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {raw} permissions are not served yet"
        )));
    }
    Ok(t)
}

async fn member(g: &Guard<'_>, p: &Principal) -> AppResult<()> {
    let ws = p.tenant.workspace_id;
    g.check("check workspace MEMBER", AuthzKind::Workspace, ws)
        .await
}

fn not_found(t: ObjectType, id: &str) -> AppError {
    AppError::not_found(Missing::Object(t.as_str()), id)
}

/// The id of a compute policy, secret scope or the tokens object of the
/// calling workspace.
async fn own_object(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    t: ObjectType,
    id: &str,
) -> AppResult<Uuid> {
    let uuid = Uuid::parse_str(id).map_err(|_| not_found(t, id))?;
    let ws = p.tenant.workspace_id;
    let found = match t {
        ObjectType::Tokens => uuid == ws,
        ObjectType::ComputePolicies => {
            let policy = uow.workspace_objects().policy(uuid).await?;
            policy.is_some_and(|x| x.workspace_id == ws)
        }
        ObjectType::SecretScopes => {
            let scope = uow.workspace_objects().scope(uuid).await?;
            scope.is_some_and(|x| x.workspace_id == ws)
        }
        _ => false,
    };
    found.then_some(uuid).ok_or_else(|| not_found(t, id))
}

/// The caller manages the object's ACL: MANAGE on a secret scope,
/// CAN_MANAGE on tokens, WORKSPACE_ADMIN for a compute policy.
async fn require_manage(g: &Guard<'_>, p: &Principal, t: ObjectType, id: Uuid) -> AppResult<()> {
    let q = match t.own_acl() {
        Some(AuthzKind::ComputePolicy) | None => Question::new(
            "can_workspace_admin",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        ),
        Some(kind) => Question::new("can_manage", kind, id),
    };
    if g.explain(&p.name, &[q]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: you need {} on this {} to see or change its permissions.",
        if t == ObjectType::ComputePolicies {
            "WORKSPACE_ADMIN"
        } else {
            t.manage_level()
        },
        t.as_str()
    )))
}

/// The direct entries of a dashboard or a Q&A space (each keeps its own
/// ACL table).
async fn analytics_direct(
    uow: &mut dyn UnitOfWork,
    (g, p): (&Guard<'_>, &Principal),
    t: ObjectType,
    id: &str,
) -> AppResult<Vec<PrivilegeAssignment>> {
    if t == ObjectType::QaSpaces {
        return qa_spaces::acl::direct(uow, (g, p), id).await;
    }
    dashboards::acl::direct(uow, (g, p), id).await
}

fn group_rows(rows: Vec<ObjectAclRow>) -> Vec<PrivilegeAssignment> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in rows {
        by.entry(r.principal).or_default().push(r.level);
    }
    by.into_iter()
        .map(|(principal, privileges)| PrivilegeAssignment {
            principal,
            privileges,
        })
        .collect()
}

/// Parsed (principal, level) pairs of a PUT/PATCH body.
fn wanted(t: ObjectType, body: &[(String, String)]) -> AppResult<Vec<(String, &'static str)>> {
    let mut out = Vec::with_capacity(body.len());
    for (principal, level) in body {
        let name = PrincipalName::parse(principal)?.into_string();
        let level = t.grantable(level)?;
        if !out.contains(&(name.clone(), level)) {
            out.push((name, level));
        }
    }
    Ok(out)
}

/// The changes a delegated ACL needs to become `want` (Replace) or to
/// gain it (Add); IS_OWNER is never touched.
fn delegated_changes(
    current: &[PrivilegeAssignment],
    want: &[(String, &str)],
    mode: Mode,
) -> Vec<RawChange> {
    let mut by: BTreeMap<String, RawChange> = BTreeMap::new();
    let entry = |by: &mut BTreeMap<String, RawChange>, p: &str| {
        by.entry(p.to_string()).or_insert_with(|| RawChange {
            principal: p.to_string(),
            add: vec![],
            remove: vec![],
        });
    };
    for (p, level) in want {
        let held = current
            .iter()
            .any(|a| a.principal == *p && a.privileges.iter().any(|l| l == level));
        if !held {
            entry(&mut by, p);
            if let Some(c) = by.get_mut(p) {
                c.add.push((*level).to_string());
            }
        }
    }
    if mode == Mode::Replace {
        for a in current {
            for level in a.privileges.iter().filter(|l| *l != "IS_OWNER") {
                if !want.iter().any(|(p, l)| *p == a.principal && l == level) {
                    entry(&mut by, &a.principal);
                    if let Some(c) = by.get_mut(&a.principal) {
                        c.remove.push(level.clone());
                    }
                }
            }
        }
    }
    by.into_values().collect()
}

impl WorkspaceObjectService {
    pub async fn get_permissions(
        &self,
        p: &Principal,
        object_type: &str,
        id: &str,
    ) -> AppResult<ObjectPermissions> {
        let g = self.core.guard("getObjectPermissions", p).await?;
        member(&g, p).await?;
        let t = served(object_type)?;
        let direct = self.direct(&g, p, t, id).await?;
        self.listing(p, t, id, direct).await
    }

    /// PUT: replaces every direct entry (IS_OWNER stays).
    pub async fn set_permissions(
        &self,
        p: &Principal,
        object_type: &str,
        id: &str,
        body: &[(String, String)],
    ) -> AppResult<ObjectPermissions> {
        self.change(
            ("setObjectPermissions", Mode::Replace),
            p,
            (object_type, id),
            body,
        )
        .await
    }

    /// PATCH: adds entries; never lowers or removes one.
    pub async fn update_permissions(
        &self,
        p: &Principal,
        object_type: &str,
        id: &str,
        body: &[(String, String)],
    ) -> AppResult<ObjectPermissions> {
        self.change(
            ("updateObjectPermissions", Mode::Add),
            p,
            (object_type, id),
            body,
        )
        .await
    }

    /// The type's levels, lowest first, with what each allows.
    pub async fn permission_levels(
        &self,
        p: &Principal,
        object_type: &str,
        id: &str,
    ) -> AppResult<Vec<LevelDoc>> {
        let g = self.core.guard("getObjectPermissionLevels", p).await?;
        member(&g, p).await?;
        let t = served(object_type)?;
        if t.own_acl().is_some() {
            let mut uow = self.core.begin(p.tenant).await?;
            own_object(uow.as_mut(), p, t, id).await?;
        }
        Ok(t.levels().to_vec())
    }

    /// Direct entries, read through the type's own service or table.
    async fn direct(
        &self,
        g: &Guard<'_>,
        p: &Principal,
        t: ObjectType,
        id: &str,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        match t {
            ObjectType::Jobs => self.jobs.get_permissions(p, id).await,
            ObjectType::Workflows => self.workflows.get_permissions(p, id).await,
            ObjectType::Computes => self.compute.get_permissions(p, id).await,
            ObjectType::DatabaseInstances => self.oltp.get_permissions(p, id).await,
            t if ai_acl::is_ai(t) => {
                let mut uow = self.core.begin(p.tenant).await?;
                ai_acl::direct(uow.as_mut(), (g, p), t, id).await
            }
            ObjectType::Dashboards | ObjectType::QaSpaces => {
                let mut uow = self.core.begin(p.tenant).await?;
                analytics_direct(uow.as_mut(), (g, p), t, id).await
            }
            _ => {
                let mut uow = self.core.begin(p.tenant).await?;
                let oid = own_object(uow.as_mut(), p, t, id).await?;
                require_manage(g, p, t, oid).await?;
                let rows = uow.workspace_objects().object_acl(t.as_str(), oid).await?;
                Ok(group_rows(rows))
            }
        }
    }

    async fn change(
        &self,
        (op, mode): (&'static str, Mode),
        p: &Principal,
        (raw, id): (&str, &str),
        body: &[(String, String)],
    ) -> AppResult<ObjectPermissions> {
        let g = self.core.guard(op, p).await?;
        member(&g, p).await?;
        let t = served(raw)?;
        let want = wanted(t, body)?;
        let delegated = match t {
            ObjectType::Jobs
            | ObjectType::Workflows
            | ObjectType::Computes
            | ObjectType::DatabaseInstances
            | ObjectType::ServingEndpoints
            | ObjectType::VectorSearchEndpoints
            | ObjectType::Dashboards
            | ObjectType::QaSpaces => {
                let current = self.direct(&g, p, t, id).await?;
                Some(delegated_changes(&current, &want, mode))
            }
            _ => None,
        };
        let direct = match delegated {
            Some(changes) if changes.is_empty() => self.direct(&g, p, t, id).await?,
            Some(changes) => self.delegate((&g, p), (t, id), changes).await?,
            None => self.change_own((&g, p), (t, id), &want, mode).await?,
        };
        self.listing(p, t, id, direct).await
    }

    /// Hand changes to the service (or table) that keeps the type's ACL.
    async fn delegate(
        &self,
        (g, p): (&Guard<'_>, &Principal),
        (t, id): (ObjectType, &str),
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        match t {
            ObjectType::Jobs => self.jobs.update_permissions(p, id, changes).await,
            ObjectType::Workflows => self.workflows.update_permissions(p, id, changes).await,
            ObjectType::Computes => self.compute.update_permissions(p, id, changes).await,
            t if ai_acl::is_ai(t) => self.change_ai((g, p), (t, id), &changes).await,
            ObjectType::Dashboards => {
                dashboards::acl::change(&self.core, (g, p), id, &changes).await
            }
            ObjectType::QaSpaces => qa_spaces::acl::change(&self.core, (g, p), id, &changes).await,
            _ => self.oltp.update_permissions(p, id, changes).await,
        }
    }

    /// Apply delegated changes to an AI endpoint's ACL with its tuples.
    async fn change_ai(
        &self,
        (g, p): (&Guard<'_>, &Principal),
        (t, id): (ObjectType, &str),
        changes: &[RawChange],
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let mut uow = self.core.begin(p.tenant).await?;
        let ops = ai_acl::apply(uow.as_mut(), (g, p), (t, id), changes).await?;
        uow.outbox().enqueue(&ops).await?;
        let rows = ai_acl::direct(uow.as_mut(), (g, p), t, id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(rows)
    }

    /// Apply a PUT/PATCH to a workspace_object_acl ACL with its tuples.
    async fn change_own(
        &self,
        (g, p): (&Guard<'_>, &Principal),
        (t, id): (ObjectType, &str),
        want: &[(String, &'static str)],
        mode: Mode,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let kind = t.own_acl().ok_or_else(|| not_found(t, id))?;
        let mut uow = self.core.begin(p.tenant).await?;
        let oid = own_object(uow.as_mut(), p, t, id).await?;
        require_manage(g, p, t, oid).await?;
        let on = object(kind, oid);
        let current = uow.workspace_objects().object_acl(t.as_str(), oid).await?;
        let mut ops = Vec::new();
        if mode == Mode::Replace {
            for row in current.iter().filter(|r| {
                !want
                    .iter()
                    .any(|(pr, l)| *pr == r.principal && *l == r.level)
            }) {
                uow.workspace_objects().remove_object_acl(row).await?;
                let tuple =
                    RelationTuple::new(row.subject.clone(), grant_relation(&row.level), on.clone());
                ops.push(TupleOp::Delete(tuple));
            }
        }
        for (principal, level) in want {
            let row = ObjectAclRow {
                object_type: t.as_str().to_string(),
                object_id: oid,
                principal: principal.clone(),
                level: (*level).to_string(),
                subject: subjects::subject(uow.as_mut(), principal).await?,
            };
            if uow.workspace_objects().add_object_acl(&row).await? {
                let tuple =
                    RelationTuple::new(row.subject.clone(), grant_relation(level), on.clone());
                ops.push(TupleOp::Write(tuple));
            }
        }
        let rows = uow.workspace_objects().object_acl(t.as_str(), oid).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(group_rows(rows))
    }

    /// Direct entries with principal types, then the admins' inherited one.
    async fn listing(
        &self,
        p: &Principal,
        t: ObjectType,
        id: &str,
        direct: Vec<PrivilegeAssignment>,
    ) -> AppResult<ObjectPermissions> {
        let mut uow = self.core.begin(p.tenant).await?;
        let mut entries = Vec::with_capacity(direct.len() + 1);
        for a in direct {
            entries.push(AclEntry {
                principal_type: principal_type(uow.as_mut(), &a.principal).await?,
                principal: a.principal,
                levels: a
                    .privileges
                    .into_iter()
                    .map(|level| AclLevel {
                        level,
                        inherited: false,
                        inherited_from: vec![],
                    })
                    .collect(),
            });
        }
        entries.push(AclEntry {
            principal: ADMINS.to_string(),
            principal_type: "group",
            levels: vec![AclLevel {
                level: t.manage_level().to_string(),
                inherited: true,
                inherited_from: vec![FROM_ADMINS.to_string()],
            }],
        });
        Ok(ObjectPermissions {
            object_type: t.as_str().to_string(),
            object_id: id.to_string(),
            entries,
        })
    }
}
