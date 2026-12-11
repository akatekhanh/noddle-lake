//! Policies compiled per principal: resolvePolicies for the query gateway,
//! and the storage-credential rule (business-spec policies.rules, AC-POL-03,
//! AC-CRED-02). Group membership comes from the directory, never a token.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::PolicyService;
use crate::application::{AppError, AppResult};
use crate::domain::policy::Identity;
use crate::domain::principal::principal_id;
use crate::domain::{AuthzKind, CompiledPolicies, Principal, TablePolicies, TableState, Tenant};
use crate::ports::UnitOfWork;

/// Most table ids one resolvePolicies call may ask about.
pub const MAX_RESOLVE_TABLES: usize = 100;

/// The credential rule's answer to an external engine.
pub const EXTERNAL_DENIED: &str = "PERMISSION_DENIED: this table has a row filter or column mask, \
     so external engines never get its storage credentials; query it through the platform.";

/// The credential rule's answer to a job whose run-as principal a policy applies to.
pub const NOT_INERT_DENIED: &str = "PERMISSION_DENIED: a row filter or column mask on this table \
     applies to you, so its storage credentials are not issued.";

/// One table of a resolvePolicies answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTable {
    pub table_id: Uuid,
    /// Whether the principal may SELECT the table; when false nothing else is said.
    pub select: bool,
    /// Policies compiled for the principal; inert ones are left out.
    pub policies: CompiledPolicies,
}

impl ResolvedTable {
    fn denied(table_id: Uuid) -> Self {
        ResolvedTable {
            table_id,
            select: false,
            policies: CompiledPolicies::default(),
        }
    }
}

/// The table's policies compiled for principal `name`.
pub(crate) async fn compile_for(
    uow: &mut dyn UnitOfWork,
    name: &str,
    policies: &TablePolicies,
) -> AppResult<CompiledPolicies> {
    let mut member_of = BTreeSet::new();
    for group in policies.groups() {
        let Some(id) = uow.groups().id_by_name(&group).await? else {
            continue;
        };
        if uow.groups().is_member(name, id).await? {
            member_of.insert(group);
        }
    }
    let who = Identity {
        name,
        groups: &member_of,
    };
    Ok(policies.compile(&who))
}

/// Storage credentials for a table with a policy: never to an external
/// engine; to an internal job only when every policy is inert for its
/// run-as principal. Nobody is exempt by role (owners included).
pub(crate) async fn storage_gate(
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    table: Uuid,
) -> AppResult<()> {
    let policies = uow.policies().table_policies(table).await?;
    if policies.is_empty() {
        return Ok(());
    }
    if p.external {
        return Err(AppError::PermissionDenied(EXTERNAL_DENIED.into()));
    }
    if compile_for(uow, &p.name, &policies).await?.is_inert() {
        Ok(())
    } else {
        Err(AppError::PermissionDenied(NOT_INERT_DENIED.into()))
    }
}

fn parse_ids(raw: &[String]) -> AppResult<Vec<Uuid>> {
    if raw.is_empty() || raw.len() > MAX_RESOLVE_TABLES {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: table_ids must list 1 to {MAX_RESOLVE_TABLES} table ids"
        )));
    }
    let mut ids = Vec::with_capacity(raw.len());
    for r in raw {
        let id = Uuid::parse_str(r).map_err(|_| {
            AppError::invalid(format!("INVALID_PARAMETER_VALUE: {r:?} is not a table id"))
        })?;
        ids.push(id);
    }
    Ok(ids)
}

async fn resolve_one(
    uow: &mut dyn UnitOfWork,
    name: &str,
    table_id: Uuid,
    allowed: bool,
) -> AppResult<ResolvedTable> {
    if !allowed {
        return Ok(ResolvedTable::denied(table_id));
    }
    let active = uow
        .tables()
        .table_by_id(table_id)
        .await?
        .is_some_and(|t| t.state == TableState::Active);
    if !active {
        return Ok(ResolvedTable::denied(table_id));
    }
    let policies = uow.policies().table_policies(table_id).await?;
    Ok(ResolvedTable {
        table_id,
        select: true,
        policies: compile_for(uow, name, &policies).await?,
    })
}

impl PolicyService {
    /// resolvePolicies: for each table id, in input order, whether the data
    /// token's principal may SELECT it and its policies compiled for that
    /// principal. Nothing is cached; every query asks again (AC-POL-04).
    pub async fn resolve(
        &self,
        tenant: Tenant,
        principal: Uuid,
        table_ids: &[String],
    ) -> AppResult<Vec<ResolvedTable>> {
        let ids = parse_ids(table_ids)?;
        let p = self.principal(tenant, principal).await?;
        let g = self.core.guard("resolvePolicies", &p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            tenant.workspace_id,
        )
        .await?;
        let selectable = g
            .filter("filter table SELECT", AuthzKind::Table, &ids)
            .await?;
        let mut uow = self.core.begin(tenant).await?;
        let mut answer = Vec::with_capacity(ids.len());
        for (id, allowed) in ids.into_iter().zip(selectable) {
            answer.push(resolve_one(uow.as_mut(), &p.name, id, allowed).await?);
        }
        Ok(answer)
    }

    /// The principal a data token names, by id, from the directory.
    async fn principal(&self, tenant: Tenant, id: Uuid) -> AppResult<Principal> {
        let mut uow = self.core.begin(tenant).await?;
        let name = uow
            .principals()
            .name_of(id)
            .await?
            .filter(|n| principal_id(n) == id)
            .ok_or_else(|| {
                AppError::Unauthenticated("the data token names an unknown principal".into())
            })?;
        // The gateway is a platform component acting for the principal.
        Ok(Principal::new(name, tenant, false))
    }
}
