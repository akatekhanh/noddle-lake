//! Declared authorization per operation (P-AUTHZ-02) and the guard that
//! enforces it. OPERATION_CHECKS mirrors `x-authz` in contracts/openapi.yaml
//! (tests/contract_guards.rs compares them); a service can only make a check
//! its operation declares, and the recording tests in application/tests prove
//! each declared check is actually made.
//!
//! Every guard first passes the workspace gate (AC-WS-01): the caller must be
//! a MEMBER of the calling workspace, whatever the operation. Every check
//! carries the contextual tuple `user:<caller> caller workspace:<ws>` so the
//! model can apply catalog bindings (authz/model.fga).

use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{AppError, AppResult};
use crate::domain::tuple::{object, user};
use crate::domain::{
    AclLevel, AdminLevel, AuthzKind, InstanceLevel, Principal, Privilege, RelationTuple,
};
use crate::ports::{Authorizer, Clock, Consistency};

/// operationId -> x-authz, one string per check (grammar in openapi.yaml).
pub const OPERATION_CHECKS: &[(&str, &[&str])] = &[
    ("getMetastoreSummary", &["authenticated"]),
    ("listCatalogs", &["filter catalog BROWSE"]),
    ("createCatalog", &["check metastore CREATE CATALOG"]),
    ("getCatalog", &["check catalog BROWSE"]),
    (
        "listSchemas",
        &["check catalog USE CATALOG", "filter schema USE SCHEMA"],
    ),
    ("createSchema", &["check catalog CREATE SCHEMA"]),
    (
        "listTables",
        &["check schema USE SCHEMA", "filter table SELECT"],
    ),
    ("getTable", &["check table SELECT"]),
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
    ("listJobs", &["filter job CAN_VIEW"]),
    ("submitJob", &["authenticated"]),
    ("getJob", &["check job CAN_VIEW"]),
    ("cancelJob", &["check job CAN_MANAGE_RUN"]),
    ("getJobPermissions", &["check job CAN_MANAGE"]),
    ("updateJobPermissions", &["check job CAN_MANAGE"]),
    ("updateCatalog", &["check catalog MANAGE"]),
    ("getBindings", &["check catalog BROWSE"]),
    ("updateBindings", &["check catalog MANAGE"]),
    ("listWorkspaces", &["filter workspace MEMBER"]),
    ("createWorkspace", &["check account ACCOUNT_ADMIN"]),
    ("getWorkspace", &["check workspace MEMBER"]),
    ("listWorkspaceMembers", &["check workspace MEMBER"]),
    (
        "updateWorkspaceMembers",
        &["check workspace WORKSPACE_ADMIN"],
    ),
    ("listGroups", &["authenticated"]),
    ("createGroup", &["check account ACCOUNT_ADMIN"]),
    ("getGroup", &["authenticated"]),
    ("patchGroup", &["check account ACCOUNT_ADMIN"]),
    ("deleteGroup", &["check account ACCOUNT_ADMIN"]),
    ("createDataToken", &["check workspace MEMBER"]),
    ("listMarts", &["filter table SELECT"]),
    ("createMart", &["check table MANAGE"]),
    ("refreshMart", &["check table MANAGE"]),
    ("getTablePolicies", &["check table MANAGE"]),
    ("setRowFilter", &["check table MANAGE"]),
    ("removeRowFilter", &["check table MANAGE"]),
    ("setColumnMask", &["check table MANAGE"]),
    ("removeColumnMask", &["check table MANAGE"]),
    (
        "resolvePolicies",
        &["check workspace MEMBER", "filter table SELECT"],
    ),
    (
        "listDatabaseInstances",
        &["filter database_instance CAN_USE"],
    ),
    ("createDatabaseInstance", &["check workspace MEMBER"]),
    ("getDatabaseInstance", &["check database_instance CAN_USE"]),
    (
        "deleteDatabaseInstance",
        &["check database_instance IS_OWNER"],
    ),
    (
        "getDatabaseInstancePermissions",
        &["check database_instance CAN_MANAGE"],
    ),
    (
        "updateDatabaseInstancePermissions",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listSyncedTables", &["check database_instance CAN_USE"]),
    (
        "createSyncedTable",
        &["check table MANAGE", "check database_instance CAN_MANAGE"],
    ),
    ("getSyncedTable", &["check database_instance CAN_USE"]),
    ("deleteSyncedTable", &["check database_instance CAN_MANAGE"]),
    (
        "refreshSyncedTable",
        &["check database_instance CAN_MANAGE"],
    ),
    ("listChangeFeeds", &["check database_instance CAN_USE"]),
    (
        "createChangeFeed",
        &["check database_instance CAN_MANAGE", "check table MODIFY"],
    ),
    ("getChangeFeed", &["check database_instance CAN_USE"]),
    ("deleteChangeFeed", &["check database_instance CAN_MANAGE"]),
    ("refreshChangeFeed", &["check database_instance CAN_MANAGE"]),
    ("getCurrentPrincipal", &["authenticated"]),
    ("getEffectivePermissions", &["check any MANAGE"]),
    ("getSchema", &["check schema USE SCHEMA"]),
    ("listAccountWorkspaces", &["check account ACCOUNT_ADMIN"]),
    (
        "listAccountWorkspaceMembers",
        &["check account ACCOUNT_ADMIN"],
    ),
    ("getDataPlanes", &["check account ACCOUNT_ADMIN"]),
];

/// The gate every guarded call passes first (AC-WS-01).
pub const WORKSPACE_GATE: &str = "can_member";

pub fn declared(op: &str) -> Option<&'static [&'static str]> {
    OPERATION_CHECKS
        .iter()
        .find(|(id, _)| *id == op)
        .map(|(_, c)| *c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Check,
    Filter,
}

/// One parsed x-authz entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckSpec {
    pub mode: Mode,
    /// None for `any` (the type comes from the request path).
    pub object_type: Option<AuthzKind>,
    /// Privilege or ACL level as written.
    pub permission: String,
    pub relation: String,
    pub when_external: bool,
}

impl CheckSpec {
    pub fn parse(spec: &str) -> Option<Self> {
        let (body, when_external) = match spec.strip_suffix(" when external") {
            Some(b) => (b, true),
            None => (spec, false),
        };
        let mut parts = body.splitn(3, ' ');
        let mode = match parts.next()? {
            "check" => Mode::Check,
            "filter" => Mode::Filter,
            _ => return None,
        };
        let ty = parts.next()?;
        let permission = parts.next()?.to_string();
        let object_type = if ty == "any" {
            None
        } else {
            Some(AuthzKind::parse(ty)?)
        };
        let relation = relation_for(object_type, &permission)?;
        Some(CheckSpec {
            mode,
            object_type,
            permission,
            relation,
            when_external,
        })
    }
}

/// The can_* relation a declared check evaluates.
fn relation_for(object_type: Option<AuthzKind>, permission: &str) -> Option<String> {
    match object_type {
        Some(AuthzKind::Job) => Some(AclLevel::parse(permission).ok()?.check_relation()),
        Some(AuthzKind::DatabaseInstance) => {
            Some(InstanceLevel::parse(permission).ok()?.check_relation())
        }
        Some(kind) if kind.is_admin_scope() => {
            let level = AdminLevel::parse(permission).ok()?;
            (level.scope() == kind.as_str()).then(|| level.check_relation())
        }
        _ => Privilege::parse(permission).ok()?.check_relation(),
    }
}

/// Use higher consistency for a while after this process changed tuples.
pub struct Freshness {
    clock: Arc<dyn Clock>,
    window: Duration,
    last_change: Mutex<Option<DateTime<Utc>>>,
}

impl Freshness {
    pub fn new(clock: Arc<dyn Clock>, window: Duration) -> Self {
        Freshness {
            clock,
            window,
            last_change: Mutex::new(None),
        }
    }

    pub fn touch(&self) {
        *self
            .last_change
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(self.clock.now());
    }

    pub fn consistency(&self) -> Consistency {
        match *self
            .last_change
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            Some(t) if self.clock.now() - t < self.window => Consistency::HigherConsistency,
            _ => Consistency::MinimizeLatency,
        }
    }
}

/// One explain question: does the subject hold `relation` on `kind:id`?
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub relation: String,
    pub kind: AuthzKind,
    pub id: Uuid,
}

impl Question {
    pub fn new(relation: impl Into<String>, kind: AuthzKind, id: Uuid) -> Self {
        Question {
            relation: relation.into(),
            kind,
            id,
        }
    }
}

/// Enforces one operation's declared checks for one principal.
pub struct Guard<'a> {
    authorizer: &'a dyn Authorizer,
    freshness: &'a Freshness,
    op: &'static str,
    declared: &'static [&'static str],
    principal: &'a Principal,
    /// Contextual tuples of every check: the calling workspace.
    context: [RelationTuple; 1],
}

impl<'a> Guard<'a> {
    pub fn new(
        authorizer: &'a dyn Authorizer,
        freshness: &'a Freshness,
        op: &'static str,
        principal: &'a Principal,
    ) -> AppResult<Self> {
        let declared = declared(op)
            .ok_or_else(|| AppError::internal(format!("operation {op} declares no x-authz")))?;
        let context = [RelationTuple::caller(
            &principal.name,
            principal.tenant.workspace_id,
        )];
        Ok(Guard {
            authorizer,
            freshness,
            op,
            declared,
            principal,
            context,
        })
    }

    /// AC-WS-01: deny unless the caller is a MEMBER of the calling workspace.
    pub async fn gate(&self) -> AppResult<()> {
        let tuple = RelationTuple::new(
            user(&self.principal.name),
            WORKSPACE_GATE,
            object(AuthzKind::Workspace, self.principal.tenant.workspace_id),
        );
        let member = self
            .authorizer
            .check(&tuple, &self.context, self.freshness.consistency())
            .await?;
        if member {
            Ok(())
        } else {
            Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: you are not a member of this workspace.".into(),
            ))
        }
    }

    pub fn principal(&self) -> &Principal {
        self.principal
    }

    fn spec(&self, spec: &str, kind: AuthzKind) -> AppResult<CheckSpec> {
        if !self.declared.contains(&spec) {
            return Err(AppError::internal(format!(
                "{}: check {spec:?} is not declared in x-authz",
                self.op
            )));
        }
        let parsed = CheckSpec::parse(spec)
            .ok_or_else(|| AppError::internal(format!("bad x-authz {spec:?}")))?;
        if parsed.object_type.is_some_and(|t| t != kind) {
            return Err(AppError::internal(format!(
                "{}: {spec:?} applied to a {}",
                self.op,
                kind.as_str()
            )));
        }
        Ok(parsed)
    }

    fn tuple(&self, spec: &CheckSpec, kind: AuthzKind, id: Uuid) -> RelationTuple {
        RelationTuple::new(
            user(&self.principal.name),
            spec.relation.clone(),
            object(kind, id),
        )
    }

    /// The operation declares `authenticated`: a valid token is enough.
    pub fn authenticated(&self) -> AppResult<()> {
        if self.declared.contains(&"authenticated") {
            Ok(())
        } else {
            Err(AppError::internal(format!(
                "{}: authenticated is not declared",
                self.op
            )))
        }
    }

    async fn evaluate(
        &self,
        spec: &str,
        kind: AuthzKind,
        id: Uuid,
    ) -> AppResult<(CheckSpec, bool)> {
        let s = self.spec(spec, kind)?;
        if s.mode != Mode::Check {
            return Err(AppError::internal(format!("{spec:?} is not a check")));
        }
        if s.when_external && !self.principal.external {
            return Ok((s, true));
        }
        let allowed = self
            .authorizer
            .check(
                &self.tuple(&s, kind, id),
                &self.context,
                self.freshness.consistency(),
            )
            .await?;
        Ok((s, allowed))
    }

    /// Evaluate a declared `check` without failing on deny.
    pub async fn allowed(&self, spec: &str, kind: AuthzKind, id: Uuid) -> AppResult<bool> {
        Ok(self.evaluate(spec, kind, id).await?.1)
    }

    /// Deny with PERMISSION_DENIED unless the declared check passes.
    pub async fn check(&self, spec: &str, kind: AuthzKind, id: Uuid) -> AppResult<()> {
        let (s, allowed) = self.evaluate(spec, kind, id).await?;
        if allowed {
            return Ok(());
        }
        Err(AppError::PermissionDenied(format!(
            "PERMISSION_DENIED: you do not have {} on this {}.",
            s.permission,
            kind.as_str()
        )))
    }

    /// Evaluate a declared `filter` over candidates; result in input order.
    pub async fn filter(&self, spec: &str, kind: AuthzKind, ids: &[Uuid]) -> AppResult<Vec<bool>> {
        let s = self.spec(spec, kind)?;
        if s.mode != Mode::Filter {
            return Err(AppError::internal(format!("{spec:?} is not a filter")));
        }
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let tuples: Vec<RelationTuple> = ids.iter().map(|id| self.tuple(&s, kind, *id)).collect();
        self.authorizer
            .batch_check(&tuples, &self.context, self.freshness.consistency())
            .await
    }

    /// Ask what `subject` holds, to describe access, never to decide this
    /// request (Authorizer::explain). The subject is placed in the calling
    /// workspace, as if it called from there, so bindings apply to it.
    pub async fn explain(&self, subject: &str, questions: &[Question]) -> AppResult<Vec<bool>> {
        if questions.is_empty() {
            return Ok(vec![]);
        }
        let context = [RelationTuple::caller(
            subject,
            self.principal.tenant.workspace_id,
        )];
        let tuples: Vec<RelationTuple> = questions
            .iter()
            .map(|q| RelationTuple::new(user(subject), q.relation.clone(), object(q.kind, q.id)))
            .collect();
        self.authorizer
            .explain(&tuples, &context, self.freshness.consistency())
            .await
    }

    /// The first result of a one-item filter.
    pub async fn filter_one(&self, spec: &str, kind: AuthzKind, id: Uuid) -> AppResult<bool> {
        Ok(self
            .filter(spec, kind, &[id])
            .await?
            .first()
            .copied()
            .unwrap_or(false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_declared_check_parses() {
        for (op, checks) in OPERATION_CHECKS {
            for c in *checks {
                if *c == "authenticated" {
                    continue;
                }
                assert!(CheckSpec::parse(c).is_some(), "{op}: {c}");
            }
        }
    }

    #[test]
    fn parses_relations() {
        let s = CheckSpec::parse("check schema EXTERNAL USE SCHEMA when external").unwrap();
        assert_eq!(s.relation, "can_external_use_schema");
        assert!(s.when_external);
        let s = CheckSpec::parse("check job CAN_MANAGE_RUN").unwrap();
        assert_eq!(s.relation, "can_manage_run");
        let s = CheckSpec::parse("filter any MANAGE").unwrap();
        assert_eq!((s.mode, s.object_type), (Mode::Filter, None));
        let s = CheckSpec::parse("check workspace WORKSPACE_ADMIN").unwrap();
        assert_eq!(s.relation, "can_workspace_admin");
        assert!(CheckSpec::parse("check workspace ACCOUNT_ADMIN").is_none());
    }
}
