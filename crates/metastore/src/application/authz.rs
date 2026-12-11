//! Declared authorization per operation (P-AUTHZ-02) and the guard that
//! enforces it. OPERATION_CHECKS mirrors `x-authz` in contracts/openapi.yaml
//! (tests/contract_guards.rs compares them); a service can only make a check
//! its operation declares, and the recording tests in application/tests prove
//! each declared check is actually made.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{AppError, AppResult};
use crate::domain::tuple::{object, user};
use crate::domain::{AclLevel, AuthzKind, Principal, Privilege, RelationTuple};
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
    ("submitJob", &["authenticated"]),
    ("getJob", &["check job CAN_VIEW"]),
    ("cancelJob", &["check job CAN_MANAGE_RUN"]),
    ("getJobPermissions", &["check job CAN_MANAGE"]),
    ("updateJobPermissions", &["check job CAN_MANAGE"]),
];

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
        let relation = if object_type == Some(AuthzKind::Job) {
            AclLevel::parse(&permission).ok()?.check_relation()
        } else {
            Privilege::parse(&permission).ok()?.check_relation()?
        };
        Some(CheckSpec {
            mode,
            object_type,
            permission,
            relation,
            when_external,
        })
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
        *self.last_change.lock().expect("poisoned") = Some(self.clock.now());
    }

    pub fn consistency(&self) -> Consistency {
        match *self.last_change.lock().expect("poisoned") {
            Some(t) if self.clock.now() - t < self.window => Consistency::HigherConsistency,
            _ => Consistency::MinimizeLatency,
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
        Ok(Guard {
            authorizer,
            freshness,
            op,
            declared,
            principal,
        })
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

    /// Evaluate a declared `check` without failing on deny.
    pub async fn allowed(&self, spec: &str, kind: AuthzKind, id: Uuid) -> AppResult<bool> {
        let s = self.spec(spec, kind)?;
        if s.mode != Mode::Check {
            return Err(AppError::internal(format!("{spec:?} is not a check")));
        }
        if s.when_external && !self.principal.external {
            return Ok(true);
        }
        self.authorizer
            .check(&self.tuple(&s, kind, id), self.freshness.consistency())
            .await
    }

    /// Deny with PERMISSION_DENIED unless the declared check passes.
    pub async fn check(&self, spec: &str, kind: AuthzKind, id: Uuid) -> AppResult<()> {
        if self.allowed(spec, kind, id).await? {
            return Ok(());
        }
        let s = CheckSpec::parse(spec).expect("validated above");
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
            .batch_check(&tuples, self.freshness.consistency())
            .await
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
    }
}
