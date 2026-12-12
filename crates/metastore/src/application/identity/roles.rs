//! Rule sets (roles on a group or service principal, read-modify-write
//! with an etag) and the run-as rule that uses them
//! (identity_objects.rules[1]; AC-ID-01).

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{IdentityService, missing};
use crate::domain::identity::{RoleGrant, role_of};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, Guard, Question};
use lake_kernel::domain::tuple::{group_members, object, user};
use lake_kernel::domain::{AuthzKind, Principal, PrincipalName, RelationTuple, TupleOp};

/// One rule set: its name, etag and grant rules (role -> principals).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    pub name: String,
    pub etag: String,
    pub grant_rules: Vec<(String, Vec<String>)>,
}

/// The identity a rule set name designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Group(Uuid),
    ServicePrincipal(Uuid),
}

impl Target {
    fn authz(self) -> (AuthzKind, Uuid, &'static str) {
        match self {
            Target::Group(id) => (AuthzKind::Group, id, "can_group_manager"),
            Target::ServicePrincipal(id) => (
                AuthzKind::ServicePrincipal,
                id,
                "can_service_principal_manager",
            ),
        }
    }
}

fn bad_name(name: &str) -> AppError {
    AppError::invalid(format!(
        "INVALID_PARAMETER_VALUE: {name} is not accounts/<account>/groups/<id>/ruleSets/default \
         or accounts/<account>/servicePrincipals/<application id>/ruleSets/default"
    ))
}

/// Resolve `accounts/{acc}/groups/{id}/ruleSets/default` or
/// `accounts/{acc}/servicePrincipals/{application_id}/ruleSets/default`.
async fn target(uow: &mut dyn UnitOfWork, p: &Principal, name: &str) -> AppResult<Target> {
    let parts: Vec<&str> = name.split('/').collect();
    let [_, account, kind, id, _, _] = parts.as_slice() else {
        return Err(bad_name(name));
    };
    if parts[0] != "accounts" || parts[4] != "ruleSets" || parts[5] != "default" {
        return Err(bad_name(name));
    }
    if Uuid::parse_str(account).ok() != Some(p.tenant.account_id) {
        return Err(missing("rule_set", name));
    }
    let uuid = Uuid::parse_str(id).map_err(|_| missing("rule_set", name))?;
    match *kind {
        "groups" => {
            uow.groups()
                .get(uuid)
                .await?
                .ok_or_else(|| missing("group", id))?;
            Ok(Target::Group(uuid))
        }
        "servicePrincipals" => {
            let sp = uow.identity().sp_by_application(uuid).await?;
            Ok(Target::ServicePrincipal(
                sp.ok_or_else(|| missing("service_principal", id))?.id,
            ))
        }
        _ => Err(bad_name(name)),
    }
}

/// The etag of a rule set: a digest of its sorted grants.
pub fn etag(roles: &[RoleGrant]) -> String {
    let mut lines: Vec<String> = roles
        .iter()
        .map(|r| format!("{}={}", r.role.name(), r.principal))
        .collect();
    lines.sort();
    let digest = Sha256::digest(lines.join("\n").as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn rule_set(name: &str, roles: &[RoleGrant]) -> RuleSet {
    let mut rules: Vec<(String, Vec<String>)> = Vec::new();
    for r in roles {
        match rules.iter_mut().find(|(role, _)| role == r.role.name()) {
            Some((_, ps)) => ps.push(r.principal.clone()),
            None => rules.push((r.role.name().to_string(), vec![r.principal.clone()])),
        }
    }
    RuleSet {
        name: name.to_string(),
        etag: etag(roles),
        grant_rules: rules,
    }
}

/// The tuple subject of a rule-set principal.
async fn subject_of(uow: &mut dyn UnitOfWork, raw: &str) -> AppResult<String> {
    let bad = || {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {raw} is not users/<name>, groups/<name> or servicePrincipals/<application id>"
        ))
    };
    let (kind, name) = raw.split_once('/').ok_or_else(bad)?;
    match kind {
        "users" => Ok(user(PrincipalName::parse(name)?.as_str())),
        "servicePrincipals" => {
            let app = Uuid::parse_str(name).map_err(|_| bad())?;
            uow.identity()
                .sp_by_application(app)
                .await?
                .ok_or_else(|| missing("service_principal", name))?;
            Ok(user(&app.to_string()))
        }
        "groups" => {
            let id = uow.directory().id_by_name(name).await?;
            Ok(group_members(id.ok_or_else(|| missing("group", name))?))
        }
        _ => Err(bad()),
    }
}

/// Deny unless the caller manages the identity (its manager role, or an
/// account admin through the identity's account), asked as the caller.
async fn require_manager(g: &Guard<'_>, t: Target) -> AppResult<()> {
    let (kind, id, relation) = t.authz();
    let caller = g.principal().name.clone();
    let q = Question::new(relation, kind, id);
    if g.explain(&caller, &[q]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: you do not manage this {}.",
        kind.as_str()
    )))
}

impl IdentityService {
    /// getRuleSet: readable by the identity's managers and account admins.
    pub async fn get_rule_set(&self, p: &Principal, name: &str) -> AppResult<RuleSet> {
        let g = self.core.guard("getRuleSet", p).await?;
        g.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let t = target(uow.as_mut(), p, name).await?;
        require_manager(&g, t).await?;
        let id = match t {
            Target::Group(id) | Target::ServicePrincipal(id) => id,
        };
        Ok(rule_set(name, &uow.identity().roles(id).await?))
    }

    /// updateRuleSet: replace the grant rules; a stale etag is ALREADY_EXISTS.
    pub async fn update_rule_set(&self, p: &Principal, req: RuleSet) -> AppResult<RuleSet> {
        let g = self.core.guard("updateRuleSet", p).await?;
        g.authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let t = target(uow.as_mut(), p, &req.name).await?;
        require_manager(&g, t).await?;
        let (kind, id, _) = t.authz();
        let current = uow.identity().roles(id).await?;
        if req.etag != etag(&current) {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: the rule set changed since it was read (stale etag); read it again".into(),
            ));
        }
        let mut wanted = Vec::new();
        for (role, principals) in &req.grant_rules {
            let level = role_of(role, matches!(t, Target::Group(_)))?;
            for principal in principals {
                let subject = subject_of(uow.as_mut(), principal).await?;
                wanted.push(RoleGrant {
                    target: id,
                    role: level,
                    principal: principal.clone(),
                    subject,
                });
            }
        }
        let on = object(kind, id);
        let mut ops = Vec::new();
        for old in current.iter().filter(|r| !wanted.contains(r)) {
            let t = RelationTuple::new(old.subject.clone(), old.role.grant_relation(), on.clone());
            ops.push(TupleOp::Delete(t));
        }
        for new in wanted.iter().filter(|r| !current.contains(r)) {
            let t = RelationTuple::new(new.subject.clone(), new.role.grant_relation(), on.clone());
            ops.push(TupleOp::Write(t));
        }
        uow.identity().replace_roles(id, &wanted).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(rule_set(&req.name, &wanted))
    }
}

/// A new group's links: its account (account admins manage it) and its
/// creator's GROUP_MANAGER role (identity_objects.rules[0]).
pub(crate) async fn link_group(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    group: Uuid,
) -> AppResult<Vec<TupleOp>> {
    let creator = RoleGrant {
        target: group,
        role: lake_kernel::domain::AdminLevel::GroupManager,
        principal: format!("users/{}", p.name),
        subject: user(&p.name),
    };
    uow.identity()
        .replace_roles(group, std::slice::from_ref(&creator))
        .await?;
    let on = object(AuthzKind::Group, group);
    Ok(vec![
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Account, p.tenant.account_id),
            "account",
            on.clone(),
        )),
        TupleOp::Write(RelationTuple::new(creator.subject, "manager", on)),
    ])
}

/// A deleted group's links and roles, its account_admin role included
/// (FAILED_PRECONDITION when it is the last holder).
pub(crate) async fn unlink_group(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    group: Uuid,
) -> AppResult<Vec<TupleOp>> {
    let on = object(AuthzKind::Group, group);
    let mut ops = vec![TupleOp::Delete(RelationTuple::new(
        object(AuthzKind::Account, p.tenant.account_id),
        "account",
        on.clone(),
    ))];
    for r in uow.identity().roles(group).await? {
        let t = RelationTuple::new(r.subject, r.role.grant_relation(), on.clone());
        ops.push(TupleOp::Delete(t));
    }
    uow.identity().replace_roles(group, &[]).await?;
    let holder = crate::domain::account_admin::AccountAdmin::group(group);
    ops.extend(super::drop_role(uow, p, &holder).await?);
    Ok(ops)
}

/// Who a job or workflow may run as, beyond the caller itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunAs {
    Caller,
    ServicePrincipal(Uuid),
    Group(Uuid),
    OtherUser,
}

/// identity_objects.rules[1]: run-as a service principal needs
/// SERVICE_PRINCIPAL_USER on it (SERVICE_PRINCIPAL_MANAGER alone is not
/// enough), a group membership or GROUP_ASSUMER, another user
/// WORKSPACE_ADMIN. Asked as the caller through `explain`, like the
/// workflow's compute references.
pub async fn check_run_as(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    run_as: &str,
) -> AppResult<RunAs> {
    if run_as == p.name {
        return Ok(RunAs::Caller);
    }
    let (kind, question, target) = match Uuid::parse_str(run_as) {
        Ok(app) if uow.identity().sp_by_application(app).await?.is_some() => {
            let sp = uow.identity().sp_by_application(app).await?;
            let id = sp.map(|s| s.id).unwrap_or(app);
            let q = Question::new(
                "can_service_principal_user",
                AuthzKind::ServicePrincipal,
                id,
            );
            (
                "SERVICE_PRINCIPAL_USER on the service principal",
                q,
                RunAs::ServicePrincipal(id),
            )
        }
        _ => match uow.directory().id_by_name(run_as).await? {
            Some(group) => {
                let q = Question::new("can_group_assumer", AuthzKind::Group, group);
                (
                    "GROUP_ASSUMER on the group, or membership",
                    q,
                    RunAs::Group(group),
                )
            }
            None => {
                let ws = p.tenant.workspace_id;
                let q = Question::new("can_workspace_admin", AuthzKind::Workspace, ws);
                (
                    "WORKSPACE_ADMIN to run as another user",
                    q,
                    RunAs::OtherUser,
                )
            }
        },
    };
    if g.explain(&p.name, &[question]).await?.first() == Some(&true) {
        return Ok(target);
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: setting run_as to {run_as} needs {kind}."
    )))
}
