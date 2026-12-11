//! Grants on securables (flows.grant, data_paths.grant_change).

use std::sync::Arc;

use uuid::Uuid;

use super::{AppError, AppResult, Core, Missing, resolve};
use crate::domain::privilege::assignments;
use crate::domain::{
    AuthzKind, Grant, Name, PermissionsChange, Principal, PrivilegeAssignment, RelationTuple,
    SchemaFullName, SecurableKind, TableFullName, TupleOp,
};
use crate::ports::UnitOfWork;

/// One requested change as it arrives (privileges still unparsed).
#[derive(Clone, Debug, Default)]
pub struct RawChange {
    pub principal: String,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Clone)]
pub struct PermissionService {
    core: Arc<Core>,
}

impl PermissionService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        PermissionService { core }
    }

    /// Callers holding MANAGE see every assignment; others see only their own.
    pub async fn get(
        &self,
        p: &Principal,
        securable_type: &str,
        full_name: &str,
        principal_filter: Option<&str>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("getPermissions", p)?;
        let kind = SecurableKind::parse(securable_type)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (authz, id) = securable(uow.as_mut(), kind, full_name).await?;
        let manage = g
            .filter("filter any MANAGE", authz, &[id])
            .await?
            .first()
            .copied()
            .unwrap_or(false);
        let grants = uow.grants().list(kind, id).await?;
        Ok(assignments(
            grants
                .into_iter()
                .filter(|gr| manage || gr.principal == p.name)
                .filter(|gr| principal_filter.is_none_or(|f| gr.principal == f)),
        ))
    }

    pub async fn update(
        &self,
        p: &Principal,
        securable_type: &str,
        full_name: &str,
        changes: Vec<RawChange>,
    ) -> AppResult<Vec<PrivilegeAssignment>> {
        let g = self.core.guard("updatePermissions", p)?;
        let kind = SecurableKind::parse(securable_type)?;
        let parsed: Vec<PermissionsChange<_>> = changes
            .iter()
            .map(|c| PermissionsChange::parse(&c.principal, &c.add, &c.remove, kind))
            .collect::<Result<_, _>>()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (authz, id) = securable(uow.as_mut(), kind, full_name).await?;
        for c in &parsed {
            for priv_ in c.add.iter().chain(&c.remove) {
                if !self
                    .core
                    .deps
                    .authorizer
                    .has_relation(authz.as_str(), &priv_.grant_relation())
                {
                    return Err(AppError::invalid(format!(
                        "INVALID_PARAMETER_VALUE: {} on a {} is not supported yet",
                        priv_.name(),
                        kind.as_str()
                    )));
                }
            }
        }
        g.check("check any MANAGE", authz, id).await?;
        let mut ops = Vec::new();
        for c in &parsed {
            for priv_ in &c.remove {
                let grant = Grant {
                    principal: c.principal.clone(),
                    privilege: priv_.name().to_string(),
                };
                if uow.grants().remove(kind, id, &grant).await? {
                    ops.push(TupleOp::Delete(RelationTuple::grant(
                        &c.principal,
                        priv_.grant_relation(),
                        authz,
                        id,
                    )));
                }
            }
            for priv_ in &c.add {
                let grant = Grant {
                    principal: c.principal.clone(),
                    privilege: priv_.name().to_string(),
                };
                if uow.grants().add(kind, id, &grant, &p.name).await? {
                    ops.push(TupleOp::Write(RelationTuple::grant(
                        &c.principal,
                        priv_.grant_relation(),
                        authz,
                        id,
                    )));
                }
            }
        }
        uow.outbox().enqueue(&ops).await?;
        let grants = uow.grants().list(kind, id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(assignments(grants))
    }
}

/// Resolve a securable by UC type and full name to its authorization object.
pub(super) async fn securable(
    uow: &mut dyn UnitOfWork,
    kind: SecurableKind,
    full_name: &str,
) -> AppResult<(AuthzKind, Uuid)> {
    let id = match kind {
        SecurableKind::Metastore => {
            let ms = resolve::metastore(uow).await?;
            if full_name != ms.id.to_string() && full_name != ms.name {
                return Err(AppError::not_found(Missing::Metastore, full_name));
            }
            ms.id
        }
        SecurableKind::Catalog => {
            resolve::catalog(uow, Name::parse(full_name)?.as_str())
                .await?
                .id
        }
        SecurableKind::Schema => {
            let n = SchemaFullName::parse(full_name)?;
            resolve::schema(uow, n.catalog.as_str(), n.schema.as_str())
                .await?
                .1
                .id
        }
        SecurableKind::Table => {
            let n = TableFullName::parse(full_name)?;
            resolve::table(
                uow,
                n.catalog.as_str(),
                n.schema.as_str(),
                n.table.as_str(),
                false,
            )
            .await?
            .2
            .id
        }
        other => {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: securable type {} is not served yet",
                other.as_str()
            )));
        }
    };
    let authz = kind.authz_kind().expect("served kinds map to authz kinds");
    Ok((authz, id))
}
