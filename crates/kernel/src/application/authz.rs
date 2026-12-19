//! Declared authorization per operation (P-AUTHZ-02) and the guard that
//! enforces it. Each context keeps its operations' x-authz table (the
//! catalog's in lake-catalog's access module, the rest in the metastore);
//! tests/contract_guards.rs compares them with contracts/openapi.yaml. A
//! service can only make a check its operation declares, and the recording
//! tests prove each declared check is actually made.
//!
//! Every guard first passes the workspace gate (AC-WS-01): the caller must be
//! a MEMBER of the calling workspace, whatever the operation. Every check
//! carries the contextual tuple `user:<caller> caller workspace:<ws>` so the
//! model can apply catalog bindings (authz/model.fga).

use std::sync::{Mutex, PoisonError};

use uuid::Uuid;

use super::freshness::{Plan, Read};
use super::{AppError, AppResult};
use crate::domain::tuple::{object, user};
use crate::domain::{AuthzKind, Principal, RelationTuple};
use crate::ports::{Authorizer, Consistency};

/// The gate every guarded call passes first (AC-WS-01).
pub const WORKSPACE_GATE: &str = "can_member";

/// operationId -> x-authz, one string per check (grammar in openapi.yaml).
pub type OperationChecks = &'static [(&'static str, &'static [&'static str])];

/// The can_* relation a check names: (object type or None for `any`,
/// privilege or level as written) -> relation, or None when the context
/// does not know that permission. Each context supplies its own vocabulary.
pub type RelationOf = fn(Option<AuthzKind>, &str) -> Option<String>;

/// One operation's declared authorization (P-AUTHZ-02): its x-authz checks
/// and the vocabulary they are written in.
#[derive(Clone, Copy, Debug)]
pub struct Declaration {
    pub op: &'static str,
    pub checks: &'static [&'static str],
    pub relation_of: RelationOf,
}

impl Declaration {
    /// The declaration of `op` in `table`, or an internal error when the
    /// operation declares no x-authz.
    pub fn find(
        table: OperationChecks,
        op: &'static str,
        relation_of: RelationOf,
    ) -> AppResult<Self> {
        let checks = table
            .iter()
            .find(|(id, _)| *id == op)
            .map(|(_, c)| *c)
            .ok_or_else(|| AppError::internal(format!("operation {op} declares no x-authz")))?;
        Ok(Declaration {
            op,
            checks,
            relation_of,
        })
    }
}

/// Whether an entry decides the request (`check`) or narrows a list (`filter`).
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
    /// Parse one x-authz entry in the vocabulary `relation_of`.
    pub fn parse(spec: &str, relation_of: RelationOf) -> Option<Self> {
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
        let relation = relation_of(object_type, &permission)?;
        Some(CheckSpec {
            mode,
            object_type,
            permission,
            relation,
            when_external,
        })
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
    /// Does the subject hold `relation` on `kind:id`?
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
    /// What recent tuple changes of the account its checks must read fresh.
    plan: Plan,
    declaration: Declaration,
    principal: &'a Principal,
    /// Contextual tuples of every check: the calling workspace, and for a
    /// support-access principal what its grant stands for (`support_context`).
    context: Vec<RelationTuple>,
    /// Whether the plan's refresh was made (None: not yet asked).
    refreshed: Mutex<Option<bool>>,
}

/// What an approved support access grant stands for while the gate has
/// admitted its principal (only into read-only operations; the HTTP gate
/// refuses every other one): the account's ACCOUNT_ADMIN and a MEMBER of
/// the calling workspace, as contextual tuples - never written to the
/// authorization store, so nothing outlives the request.
pub fn support_context(principal: &Principal) -> Vec<RelationTuple> {
    if principal.support_staff().is_none() {
        return Vec::new();
    }
    let tenant = principal.tenant;
    vec![
        RelationTuple::new(
            user(&principal.name),
            "admin",
            object(AuthzKind::Account, tenant.account_id),
        ),
        RelationTuple::new(
            user(&principal.name),
            "member",
            object(AuthzKind::Workspace, tenant.workspace_id),
        ),
    ]
}

impl<'a> Guard<'a> {
    /// The guard of `declaration` for `principal`; call `gate` before any check.
    pub fn new(
        authorizer: &'a dyn Authorizer,
        plan: Plan,
        declaration: Declaration,
        principal: &'a Principal,
    ) -> Self {
        let mut context = vec![RelationTuple::caller(
            &principal.name,
            principal.tenant.workspace_id,
        )];
        context.extend(support_context(principal));
        Guard {
            authorizer,
            plan,
            declaration,
            principal,
            context,
            refreshed: Mutex::new(None),
        }
    }

    /// The consistency `check` (with contextual tuples `context`) reads at.
    async fn consistency(&self, check: &RelationTuple, context: &[RelationTuple]) -> Consistency {
        let calling = self.principal.tenant.workspace_id;
        match self.plan.read(check, calling) {
            Read::Cached => Consistency::MinimizeLatency,
            Read::Fresh => Consistency::HigherConsistency,
            // The refresh stores one answer, cached under the guard's own
            // contextual tuples: only checks that share them may use it.
            Read::Refreshed if context == self.context && self.refresh().await => {
                Consistency::MinimizeLatency
            }
            Read::Refreshed => Consistency::HigherConsistency,
        }
    }

    /// Make the plan's refresh once (application::freshness); whether it
    /// was made. A failed refresh leaves the checks reading fresh.
    async fn refresh(&self) -> bool {
        if let Some(done) = *self
            .refreshed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            return done;
        }
        let calling = self.principal.tenant.workspace_id;
        let done = match self.plan.refresh(&self.principal.name, calling) {
            Some(t) => self
                .authorizer
                .refresh(self.account(), &[t], &self.context)
                .await
                .unwrap_or(false),
            None => false,
        };
        *self
            .refreshed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(done);
        done
    }

    /// Answer `tuples` in input order: the ones no recent change reaches
    /// from the caches, the rest fresh (one request per consistency).
    async fn ask_many(
        &self,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        explain: bool,
    ) -> AppResult<Vec<bool>> {
        let mut levels = Vec::with_capacity(tuples.len());
        for t in tuples {
            levels.push(self.consistency(t, context).await);
        }
        let mut out = vec![false; tuples.len()];
        for level in [Consistency::MinimizeLatency, Consistency::HigherConsistency] {
            let at: Vec<usize> = (0..tuples.len()).filter(|i| levels[*i] == level).collect();
            if at.is_empty() {
                continue;
            }
            let part: Vec<RelationTuple> = at.iter().map(|i| tuples[*i].clone()).collect();
            let account = self.account();
            let answers = if explain {
                self.authorizer
                    .explain(account, &part, context, level)
                    .await?
            } else {
                self.authorizer
                    .batch_check(account, &part, context, level)
                    .await?
            };
            if answers.len() != part.len() {
                return Err(AppError::internal(format!(
                    "{} answers to {} checks",
                    answers.len(),
                    part.len()
                )));
            }
            for (i, a) in at.into_iter().zip(answers) {
                out[i] = a;
            }
        }
        Ok(out)
    }

    /// AC-WS-01: deny unless the caller is a MEMBER of the calling workspace.
    pub async fn gate(&self) -> AppResult<()> {
        let tuple = RelationTuple::new(
            user(&self.principal.name),
            WORKSPACE_GATE,
            object(AuthzKind::Workspace, self.principal.tenant.workspace_id),
        );
        let consistency = self.consistency(&tuple, &self.context).await;
        let member = self
            .authorizer
            .check(self.account(), &tuple, &self.context, consistency)
            .await?;
        if member {
            Ok(())
        } else {
            Err(AppError::PermissionDenied(
                "PERMISSION_DENIED: you are not a member of this workspace.".into(),
            ))
        }
    }

    /// The caller.
    pub fn principal(&self) -> &Principal {
        self.principal
    }

    /// The caller's account: its authorization store answers every check.
    fn account(&self) -> Uuid {
        self.principal.tenant.account_id
    }

    /// Whether the operation declares exactly this x-authz entry.
    pub fn declares(&self, spec: &str) -> bool {
        self.declaration.checks.contains(&spec)
    }

    fn spec(&self, spec: &str, kind: AuthzKind) -> AppResult<CheckSpec> {
        if !self.declares(spec) {
            return Err(AppError::internal(format!(
                "{}: check {spec:?} is not declared in x-authz",
                self.declaration.op
            )));
        }
        let parsed = CheckSpec::parse(spec, self.declaration.relation_of)
            .ok_or_else(|| AppError::internal(format!("bad x-authz {spec:?}")))?;
        if parsed.object_type.is_some_and(|t| t != kind) {
            return Err(AppError::internal(format!(
                "{}: {spec:?} applied to a {}",
                self.declaration.op,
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
        if self.declares("authenticated") {
            Ok(())
        } else {
            Err(AppError::internal(format!(
                "{}: authenticated is not declared",
                self.declaration.op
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
        let tuple = self.tuple(&s, kind, id);
        let consistency = self.consistency(&tuple, &self.context).await;
        let allowed = self
            .authorizer
            .check(self.account(), &tuple, &self.context, consistency)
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
        self.ask_many(&tuples, &self.context, false).await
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
        self.ask_many(&tuples, &context, true).await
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
    use crate::domain::Tenant;

    #[test]
    fn only_support_principals_get_the_grant_context() {
        let tenant = Tenant::dev();
        assert!(support_context(&Principal::new("ada", tenant, true)).is_empty());
        let support = Principal::support("sam", tenant);
        let ctx = support_context(&support);
        assert_eq!(ctx.len(), 2);
        assert_eq!(
            ctx[0],
            RelationTuple::new(
                user("support:sam"),
                "admin",
                object(AuthzKind::Account, tenant.account_id)
            )
        );
        assert_eq!(ctx[1].relation, "member");
    }
}
