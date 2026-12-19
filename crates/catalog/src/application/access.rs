//! catalog_access, enforced: every catalog service asks `require`, `permits`
//! or `visible` with an access path and the securable it reaches; the pure
//! decision (domain::access) names the checks, the policy rule and the
//! credential scope, and they are made here through the operation's guard.
//! OPERATION_CHECKS is the x-authz of the catalog's operations
//! (tests/contract_guards.rs compares it with contracts/openapi.yaml; the
//! recording tests prove each operation makes exactly those checks).

use lake_kernel::application::authz::OperationChecks;
use lake_kernel::application::{AppError, AppResult, Declaration, Guard};
use lake_kernel::domain::{AdminLevel, AuthzKind, Principal};
use uuid::Uuid;

use super::policies::{EXTERNAL_DENIED, NOT_INERT_DENIED, compile_for};
use crate::domain::access::decide;
use crate::domain::{
    AccessPath, AccessRequest, Decision, Engine, On, PolicyRule, Privilege, Requirement,
    SecurableKind, descriptor,
};
use crate::ports::CatalogUnitOfWork;

/// operationId -> x-authz of every catalog operation, one string per check
/// (grammar in openapi.yaml).
pub const OPERATION_CHECKS: OperationChecks = &[
    ("getMetastoreSummary", &["authenticated"]),
    ("listCatalogs", &["filter catalog BROWSE"]),
    (
        "createCatalog",
        &[
            "check metastore CREATE CATALOG",
            // Foreign catalogs only (ADR-032; openapi createCatalog description).
            "check connection CREATE FOREIGN CATALOG",
        ],
    ),
    ("getCatalog", &["check catalog BROWSE"]),
    (
        "listSchemas",
        &["check catalog BROWSE", "filter schema READ METADATA"],
    ),
    ("createSchema", &["check catalog CREATE SCHEMA"]),
    (
        "listTables",
        &["check schema READ METADATA", "filter table READ METADATA"],
    ),
    ("getTable", &["check table READ METADATA"]),
    ("updateTable", &["check table MODIFY"]),
    ("getPermissions", &["filter any MANAGE"]),
    ("updatePermissions", &["check any MANAGE"]),
    (
        "generateTemporaryTableCredentials",
        &[
            "check table SELECT",
            "check table MODIFY",
            "check schema EXTERNAL USE SCHEMA when external",
        ],
    ),
    ("icebergGetConfig", &["check catalog USE CATALOG"]),
    (
        "icebergListNamespaces",
        &["check catalog USE CATALOG", "filter schema USE SCHEMA"],
    ),
    ("icebergCreateNamespace", &["check catalog CREATE SCHEMA"]),
    ("icebergLoadNamespace", &["check schema USE SCHEMA"]),
    ("icebergNamespaceExists", &["check schema USE SCHEMA"]),
    (
        "icebergListTables",
        &["check schema USE SCHEMA", "filter table SELECT"],
    ),
    (
        "icebergCreateTable",
        &[
            "check schema CREATE TABLE",
            "check schema EXTERNAL USE SCHEMA when external",
        ],
    ),
    (
        "icebergLoadTable",
        &[
            "check table SELECT",
            "filter table MODIFY",
            "check schema EXTERNAL USE SCHEMA when external",
        ],
    ),
    ("icebergTableExists", &["check table SELECT"]),
    ("icebergCommitTable", &["check table MODIFY"]),
    ("icebergDropTable", &["check table MANAGE"]),
    ("icebergCommitTransaction", &["check table MODIFY"]),
    ("updateCatalog", &["check catalog MANAGE"]),
    ("deleteCatalog", &["check catalog MANAGE"]),
    ("getBindings", &["check catalog BROWSE"]),
    ("updateBindings", &["check catalog MANAGE"]),
    ("getTablePolicies", &["check table MANAGE"]),
    ("setRowFilter", &["check table MANAGE"]),
    ("removeRowFilter", &["check table MANAGE"]),
    ("setColumnMask", &["check table MANAGE"]),
    ("removeColumnMask", &["check table MANAGE"]),
    (
        "resolvePolicies",
        &["check workspace MEMBER", "filter table SELECT"],
    ),
    ("getEffectivePermissions", &["check any MANAGE"]),
    ("getSchema", &["check schema READ METADATA"]),
    ("listVolumes", &["filter volume READ METADATA"]),
    ("createVolume", &["check schema CREATE VOLUME"]),
    ("getVolume", &["check volume READ METADATA"]),
    ("updateVolume", &["check volume MANAGE"]),
    ("deleteVolume", &["check volume MANAGE"]),
    ("listFunctions", &["filter function READ METADATA"]),
    ("createFunction", &["check schema CREATE FUNCTION"]),
    ("getFunction", &["check function READ METADATA"]),
    ("updateFunction", &["check function MANAGE"]),
    ("deleteFunction", &["check function MANAGE"]),
    (
        "listRegisteredModels",
        &["filter registered_model READ METADATA"],
    ),
    ("createRegisteredModel", &["check schema CREATE MODEL"]),
    (
        "getRegisteredModel",
        &["check registered_model READ METADATA"],
    ),
    ("updateRegisteredModel", &["check registered_model MANAGE"]),
    ("deleteRegisteredModel", &["check registered_model MANAGE"]),
    (
        "listModelVersions",
        &["check registered_model READ METADATA"],
    ),
    (
        "createModelVersion",
        &["check registered_model CREATE MODEL VERSION"],
    ),
    (
        "createAgentVersion",
        &["check registered_model CREATE MODEL VERSION"],
    ),
    (
        "setRegisteredModelAlias",
        &["check registered_model MANAGE"],
    ),
    (
        "deleteRegisteredModelAlias",
        &["check registered_model MANAGE"],
    ),
    (
        "listStorageCredentials",
        &["filter storage_credential READ METADATA"],
    ),
    (
        "createStorageCredential",
        &["check metastore CREATE STORAGE CREDENTIAL"],
    ),
    (
        "getStorageCredential",
        &["check storage_credential READ METADATA"],
    ),
    (
        "updateStorageCredential",
        &["check storage_credential MANAGE"],
    ),
    (
        "deleteStorageCredential",
        &["check storage_credential MANAGE"],
    ),
    (
        "listExternalLocations",
        &["filter external_location READ METADATA"],
    ),
    (
        "createExternalLocation",
        &["check metastore CREATE EXTERNAL LOCATION"],
    ),
    (
        "getExternalLocation",
        &["check external_location READ METADATA"],
    ),
    (
        "updateExternalLocation",
        &["check external_location MANAGE"],
    ),
    (
        "deleteExternalLocation",
        &["check external_location MANAGE"],
    ),
    ("listConnections", &["filter connection READ METADATA"]),
    ("createConnection", &["check metastore CREATE CONNECTION"]),
    ("getConnection", &["check connection READ METADATA"]),
    ("updateConnection", &["check connection MANAGE"]),
    ("deleteConnection", &["check connection MANAGE"]),
    (
        "listServiceCredentials",
        &["filter service_credential READ METADATA"],
    ),
    (
        "createServiceCredential",
        &["check metastore CREATE SERVICE CREDENTIAL"],
    ),
    (
        "getServiceCredential",
        &["check service_credential READ METADATA"],
    ),
    (
        "updateServiceCredential",
        &["check service_credential MANAGE"],
    ),
    (
        "deleteServiceCredential",
        &["check service_credential MANAGE"],
    ),
];

/// The can_* relation a catalog x-authz entry evaluates: admin-scope levels
/// on accounts and workspaces, privileges on everything else the catalog
/// checks; workspace objects are not the catalog's.
pub fn relation_of(object_type: Option<AuthzKind>, permission: &str) -> Option<String> {
    match object_type {
        Some(
            AuthzKind::Job
            | AuthzKind::DatabaseInstance
            | AuthzKind::Platform
            | AuthzKind::Compute
            | AuthzKind::Workflow
            | AuthzKind::ComputePolicy
            | AuthzKind::SecretScope
            | AuthzKind::Tokens,
        ) => None,
        Some(kind) if kind.is_admin_scope() => {
            let level = AdminLevel::parse(permission).ok()?;
            (level.scope() == kind.as_str()).then(|| level.check_relation())
        }
        _ => Privilege::parse(permission).ok()?.check_relation(),
    }
}

/// The declaration of catalog operation `op`.
pub fn declaration(op: &'static str) -> AppResult<Declaration> {
    let metric_views = super::metric_views::OPERATION_CHECKS;
    if metric_views.iter().any(|(id, _)| *id == op) {
        return Declaration::find(metric_views, op, relation_of);
    }
    Declaration::find(OPERATION_CHECKS, op, relation_of)
}

/// The securable an access reaches: its type, id and its parent's id (for
/// requirements on the parent, such as EXTERNAL USE SCHEMA on a table's schema).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: SecurableKind,
    pub id: Uuid,
    pub parent: Option<Uuid>,
}

impl Target {
    /// A securable whose parent no requirement names.
    pub fn of(kind: SecurableKind, id: Uuid) -> Self {
        Target {
            kind,
            id,
            parent: None,
        }
    }

    /// A securable and its parent.
    pub fn within(kind: SecurableKind, id: Uuid, parent: Uuid) -> Self {
        Target {
            kind,
            id,
            parent: Some(parent),
        }
    }
}

fn engine(p: &Principal) -> Engine {
    if p.external {
        Engine::External
    } else {
        Engine::Internal
    }
}

/// The decision for `path` on `kind`, for the guard's caller.
pub fn decision(g: &Guard<'_>, path: AccessPath, kind: SecurableKind) -> AppResult<Decision> {
    let request = AccessRequest {
        path,
        securable: kind,
        engine: engine(g.principal()),
    };
    Ok(decide(&request)?)
}

/// The object a requirement is checked on.
fn object_of(target: &Target, r: &Requirement) -> AppResult<(AuthzKind, Uuid)> {
    let d = descriptor(target.kind);
    let (kind, id) = match r.on {
        On::Itself => (target.kind, Some(target.id)),
        On::Parent => match d.parent {
            Some(parent) => (parent, target.parent),
            None => (target.kind, None),
        },
    };
    let authz = descriptor(kind).authz_type;
    match (authz, id) {
        (Some(authz), Some(id)) => Ok((authz, id)),
        _ => Err(AppError::internal(format!(
            "{} has no {:?} object to check {} on",
            target.kind.as_str(),
            r.on,
            r.privilege.name()
        ))),
    }
}

/// The x-authz entry a requirement is: the operation's entry for this
/// object type, else its `any` entry. An undeclared one is refused by the guard.
fn spec(g: &Guard<'_>, mode: &str, authz: AuthzKind, r: &Requirement) -> String {
    let suffix = if r.external_only {
        " when external"
    } else {
        ""
    };
    let privilege = r.privilege.name();
    let exact = format!("{mode} {} {privilege}{suffix}", authz.as_str());
    if g.declares(&exact) {
        return exact;
    }
    let any = format!("{mode} any {privilege}{suffix}");
    if g.declares(&any) { any } else { exact }
}

/// Make the decision's checks; deny with PERMISSION_DENIED at the first
/// that fails. A path with no check needs an authenticated caller.
pub async fn require(g: &Guard<'_>, path: AccessPath, target: Target) -> AppResult<Decision> {
    let decision = decision(g, path, target.kind)?;
    if decision.requirements.is_empty() {
        g.authenticated()?;
    }
    for r in &decision.requirements {
        let (authz, id) = object_of(&target, r)?;
        g.check(&spec(g, "check", authz, r), authz, id).await?;
    }
    Ok(decision)
}

/// Whether every check of the decision passes, without denying.
pub async fn permits(g: &Guard<'_>, path: AccessPath, target: Target) -> AppResult<bool> {
    let decision = decision(g, path, target.kind)?;
    for r in &decision.requirements {
        let (authz, id) = object_of(&target, r)?;
        if !g.allowed(&spec(g, "check", authz, r), authz, id).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Which of `ids` (all of type `kind`) the path reaches, in input order,
/// with one batch check (the operation's `filter` entry).
pub async fn visible(
    g: &Guard<'_>,
    path: AccessPath,
    kind: SecurableKind,
    ids: &[Uuid],
) -> AppResult<Vec<bool>> {
    let decision = decision(g, path, kind)?;
    let [r] = decision.requirements.as_slice() else {
        return Err(AppError::internal(format!(
            "{path:?} on a {} is not one filter",
            kind.as_str()
        )));
    };
    let authz = descriptor(kind)
        .authz_type
        .filter(|_| r.on == On::Itself && !r.external_only)
        .ok_or_else(|| AppError::internal(format!("{path:?} cannot filter {}", kind.as_str())))?;
    g.filter(&spec(g, "filter", authz, r), authz, ids).await
}

/// Whether the path reaches one object (a one-item `visible`).
pub async fn visible_one(
    g: &Guard<'_>,
    path: AccessPath,
    kind: SecurableKind,
    id: Uuid,
) -> AppResult<bool> {
    Ok(visible(g, path, kind, &[id])
        .await?
        .first()
        .copied()
        .unwrap_or(false))
}

/// The decision's policy rule for storage credentials on `table`: never to
/// an external engine when the table has a policy; to an internal job only
/// when every policy is inert for its run-as principal. Nobody is exempt by
/// role (owners included) (AC-POL-03, AC-CRED-02).
pub async fn credential_policies(
    uow: &mut dyn CatalogUnitOfWork,
    p: &Principal,
    table: Uuid,
    decision: &Decision,
) -> AppResult<()> {
    let rule = decision.policies;
    if !matches!(
        rule,
        PolicyRule::CredentialsWhenAbsent | PolicyRule::CredentialsWhenInert
    ) {
        return Ok(());
    }
    let policies = uow.policies().table_policies(table).await?;
    if policies.is_empty() {
        return Ok(());
    }
    if rule == PolicyRule::CredentialsWhenAbsent {
        return Err(AppError::PermissionDenied(EXTERNAL_DENIED.into()));
    }
    if compile_for(uow, &p.name, &policies).await?.is_inert() {
        Ok(())
    } else {
        Err(AppError::PermissionDenied(NOT_INERT_DENIED.into()))
    }
}

#[cfg(test)]
mod tests {
    use lake_kernel::application::authz::CheckSpec;

    use super::*;

    #[test]
    fn every_declared_check_parses() {
        let metric_views = super::super::metric_views::OPERATION_CHECKS;
        for (op, checks) in OPERATION_CHECKS.iter().chain(metric_views) {
            for c in *checks {
                if *c == "authenticated" {
                    continue;
                }
                assert!(CheckSpec::parse(c, relation_of).is_some(), "{op}: {c}");
            }
        }
    }
}
