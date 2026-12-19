//! Q&A spaces (phase 16, business-spec ai.qa_spaces, workspace_objects
//! qa_space): CRUD here; the caller's level and the ACL through the
//! permissions API in `acl`; the AI gateway's session in `session`. Only
//! the definition (M1) is kept: questions, answers, conversations and
//! feedback live in the AI gateway, and an answer's rows go from the query
//! gateway to the browser (data_paths qa_space_answer), so none of them
//! reaches this service.

pub(crate) mod acl;
pub mod session;

use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use crate::domain::ai::ServingLevel;
use crate::domain::compute::{ComputeKind, ComputeLevel};
use crate::domain::qa_spaces::{Definition, QaSpace, QaSpaceKey, QaSpaceLevel};
use crate::ports::UnitOfWork;
use lake_kernel::application::authz::{Guard, OperationChecks, Question};
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing, PageRequest};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

/// Server maximum page size of listQaSpaces.
pub const MAX_SPACES: usize = 200;

/// operationId -> x-authz of the Q&A space operations the metastore serves
/// (openapi tag qa_spaces); application::authz chains them into its tables.
pub const QA_SPACE_OPERATION_CHECKS: OperationChecks = &[
    ("listQaSpaces", &["check workspace MEMBER"]),
    ("createQaSpace", &["check workspace MEMBER"]),
    ("getQaSpace", &["check qa_space CAN_VIEW"]),
    ("updateQaSpace", &["check qa_space CAN_EDIT"]),
    ("deleteQaSpace", &["check qa_space CAN_MANAGE"]),
];

/// A space as one caller sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct QaSpaceView {
    pub space: QaSpace,
    /// The caller's level (workspace admins hold CAN_MANAGE on every one).
    pub caller_level: Option<QaSpaceLevel>,
}

impl QaSpaceView {
    /// The definition this caller sees (curation from CAN_EDIT up).
    pub fn definition(&self) -> Definition {
        self.space.definition_for(self.caller_level)
    }

    pub fn curation_visible(&self) -> bool {
        crate::domain::qa_spaces::sees_curation(self.caller_level)
    }
}

#[derive(Clone)]
pub struct QaSpaceService {
    core: Arc<Core>,
}

fn missing(id: &str) -> AppError {
    AppError::not_found(Missing::Object("Q&A space"), id)
}

/// The space `id` of the calling workspace.
pub(crate) async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<QaSpace> {
    let uuid = Uuid::parse_str(id).map_err(|_| missing(id))?;
    uow.qa_spaces().get(uuid).await?.ok_or_else(|| missing(id))
}

/// Whether the editor holds `relation` on `kind:id` (asked as the caller).
async fn editor_holds(
    g: &Guard<'_>,
    p: &Principal,
    relation: String,
    on: (AuthzKind, Uuid),
) -> AppResult<bool> {
    let q = Question::new(relation, on.0, on.1);
    Ok(g.explain(&p.name, &[q]).await?.first() == Some(&true))
}

/// A warehouse the editor names: a SQL warehouse of the workspace they
/// hold CAN_USE on (as a dashboard's).
async fn warehouse_usable(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    id: Uuid,
) -> AppResult<()> {
    let refused = |why: &str| {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: warehouse {id} {why}; pick a SQL warehouse you can use"
        ))
    };
    let Some(c) = uow.computes().get(id).await? else {
        return Err(refused("is not a compute of this workspace"));
    };
    if c.kind != ComputeKind::SqlWarehouse {
        return Err(refused("is not a SQL warehouse"));
    }
    let relation = ComputeLevel::CanUse.check_relation();
    if !editor_holds(g, p, relation, (AuthzKind::Compute, c.id)).await? {
        return Err(refused("is one you do not have CAN_USE on"));
    }
    Ok(())
}

/// A chat endpoint the editor names: a serving endpoint of the workspace
/// they may query (each asker still needs CAN_QUERY on it).
async fn endpoint_usable(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    p: &Principal,
    name: &str,
) -> AppResult<()> {
    let refused = || {
        AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: chat_endpoint {name} is not a serving endpoint you can query; pick one, or leave it empty for the workspace's chat default"
        ))
    };
    let Some(e) = uow.ai().endpoint_by_name(name).await? else {
        return Err(refused());
    };
    let relation = ServingLevel::CanQuery.check_relation();
    if !editor_holds(g, p, relation, (AuthzKind::ServingEndpoint, e.id)).await? {
        return Err(refused());
    }
    Ok(())
}

/// The checks a definition needs beyond its own rules: the warehouse and
/// the endpoint, when new to this space.
async fn check_definition(
    (g, uow, p): (&Guard<'_>, &mut dyn UnitOfWork, &Principal),
    d: &Definition,
    previous: Option<&Definition>,
) -> AppResult<()> {
    if let Some(w) = d.warehouse_id
        && previous.and_then(|x| x.warehouse_id) != Some(w)
    {
        warehouse_usable(g, uow, p, w).await?;
    }
    if let Some(e) = d.chat_endpoint.as_deref()
        && previous.and_then(|x| x.chat_endpoint.as_deref()) != Some(e)
    {
        endpoint_usable(g, uow, p, e).await?;
    }
    Ok(())
}

impl QaSpaceService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        QaSpaceService { core }
    }

    async fn view(&self, g: &Guard<'_>, space: QaSpace) -> AppResult<QaSpaceView> {
        let caller_level = acl::level_of(g, &space).await?;
        Ok(QaSpaceView {
            caller_level,
            space,
        })
    }

    /// Spaces of the calling workspace the caller holds CAN_VIEW on, by title.
    pub async fn list(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<(Vec<QaSpaceView>, Option<String>)> {
        let g = self.core.guard("listQaSpaces", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_SPACES,
            self.core.deps.settings.list_scan_budget,
        )?;
        while let Some(n) = cur.next_fetch() {
            let after = cur.after().map(QaSpaceKey::decode).transpose()?;
            let batch = uow.qa_spaces().list(after.as_ref(), n).await?;
            let levels = acl::levels(&g, &batch).await?;
            let shown: Vec<bool> = levels.iter().map(Option::is_some).collect();
            let rows: Vec<(QaSpace, Option<QaSpaceLevel>)> =
                batch.into_iter().zip(levels).collect();
            cur.absorb(rows, shown, n, |(s, _)| QaSpaceKey::of(s).encode());
        }
        let (rows, next) = cur.finish();
        let views = rows
            .into_iter()
            .map(|(space, caller_level)| QaSpaceView {
                space,
                caller_level,
            })
            .collect();
        Ok((views, next))
    }

    /// The caller becomes IS_OWNER.
    pub async fn create(&self, p: &Principal, raw: serde_json::Value) -> AppResult<QaSpaceView> {
        let g = self.core.guard("createQaSpace", p).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            p.tenant.workspace_id,
        )
        .await?;
        let definition = Definition::parse(raw)?;
        let mut uow = self.core.begin(p.tenant).await?;
        check_definition((&g, uow.as_mut(), p), &definition, None).await?;
        let now = self.core.now();
        let s = QaSpace {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            owner: p.name.clone(),
            definition,
            created_at: now,
            created_by: p.name.clone(),
            updated_at: now,
            updated_by: p.name.clone(),
        };
        uow.qa_spaces().insert(&s).await?;
        uow.outbox()
            .enqueue(&[
                TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::QaSpace, s.id)),
                TupleOp::Write(RelationTuple::workspace(
                    AuthzKind::QaSpace,
                    s.id,
                    s.workspace_id,
                )),
            ])
            .await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(QaSpaceView {
            caller_level: Some(QaSpaceLevel::IsOwner),
            space: s,
        })
    }

    /// A caller without CAN_VIEW gets NOT_FOUND (it is never listed either).
    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<QaSpaceView> {
        let g = self.core.guard("getQaSpace", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let s = load(uow.as_mut(), id).await?;
        match g
            .check("check qa_space CAN_VIEW", AuthzKind::QaSpace, s.id)
            .await
        {
            Err(AppError::PermissionDenied(_)) => return Err(missing(id)),
            other => other?,
        }
        self.view(&g, s).await
    }

    /// Replaces the definition (CAN_EDIT).
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        raw: serde_json::Value,
    ) -> AppResult<QaSpaceView> {
        let g = self.core.guard("updateQaSpace", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut s = load(uow.as_mut(), id).await?;
        g.check("check qa_space CAN_EDIT", AuthzKind::QaSpace, s.id)
            .await?;
        let definition = Definition::parse(raw)?;
        check_definition((&g, uow.as_mut(), p), &definition, Some(&s.definition)).await?;
        s.definition = definition;
        s.updated_at = self.core.now();
        s.updated_by = p.name.clone();
        uow.qa_spaces().update(&s).await?;
        self.core.commit(uow, p.tenant).await?;
        self.view(&g, s).await
    }

    /// Deletes the space and its ACL (CAN_MANAGE).
    pub async fn delete(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteQaSpace", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let s = load(uow.as_mut(), id).await?;
        g.check("check qa_space CAN_MANAGE", AuthzKind::QaSpace, s.id)
            .await?;
        let mut ops = acl::revoke_all(uow.as_mut(), s.id).await?;
        ops.push(TupleOp::Delete(RelationTuple::owner(
            &s.owner,
            AuthzKind::QaSpace,
            s.id,
        )));
        ops.push(TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::QaSpace,
            s.id,
            s.workspace_id,
        )));
        uow.outbox().enqueue(&ops).await?;
        uow.qa_spaces().delete(s.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(())
    }
}
