//! Secret scopes (workspace_objects.secret_scope): the control plane keeps
//! names, key names and ACLs; values live in the workspace's data plane.
//! The creator gets MANAGE; workspace admins manage every scope.

use uuid::Uuid;

use super::WorkspaceObjectService;
use super::policies::{creator_row, drop_acl};
use crate::domain::identity::SecretScope;
use crate::domain::wsobjects::grant_relation;
use crate::ports::ConnectionSecretOptions;
use lake_kernel::application::{AppError, AppResult, Missing, Question};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

const SCOPES: &str = "secret-scopes";

fn not_found(id: &str) -> AppError {
    AppError::not_found(Missing::Object("secret_scope"), id)
}

/// `[A-Za-z0-9_.-]{1,128}`, the Databricks scope name rule.
fn check_name(name: &str) -> AppResult<()> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        return Ok(());
    }
    Err(AppError::invalid(
        "INVALID_PARAMETER_VALUE: a scope name is 1 to 128 letters, digits, '_', '-' or '.'",
    ))
}

impl WorkspaceObjectService {
    async fn load_scope(
        &self,
        uow: &mut dyn crate::ports::UnitOfWork,
        p: &Principal,
        id: &str,
    ) -> AppResult<SecretScope> {
        let uuid = Uuid::parse_str(id).map_err(|_| not_found(id))?;
        let scope = uow.workspace_objects().scope(uuid).await?;
        scope
            .filter(|s| s.workspace_id == p.tenant.workspace_id)
            .ok_or_else(|| not_found(id))
    }

    /// Scopes the caller can READ.
    pub async fn list_scopes(&self, p: &Principal) -> AppResult<Vec<SecretScope>> {
        let g = self.core.guard("listSecretScopes", p).await?;
        let ws = p.tenant.workspace_id;
        g.check("check workspace MEMBER", AuthzKind::Workspace, ws)
            .await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let scopes = uow.workspace_objects().scopes(ws).await?;
        let questions: Vec<Question> = scopes
            .iter()
            .map(|s| Question::new("can_read", AuthzKind::SecretScope, s.id))
            .collect();
        let readable = g.explain(&p.name, &questions).await?;
        Ok(scopes
            .into_iter()
            .zip(readable)
            .filter_map(|(s, ok)| ok.then_some(s))
            .collect())
    }

    /// A new scope; its creator holds MANAGE.
    pub async fn create_scope(&self, p: &Principal, name: &str) -> AppResult<SecretScope> {
        let g = self.core.guard("createSecretScope", p).await?;
        let ws = p.tenant.workspace_id;
        g.check("check workspace MEMBER", AuthzKind::Workspace, ws)
            .await?;
        let name = name.trim();
        check_name(name)?;
        let scope = SecretScope {
            id: self.core.new_id(),
            workspace_id: ws,
            name: name.to_string(),
            created_by: p.name.clone(),
            created_at: self.core.now(),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        uow.workspace_objects().insert_scope(&scope).await?;
        let row = creator_row(SCOPES, scope.id, &p.name, "MANAGE");
        uow.workspace_objects().add_object_acl(&row).await?;
        let on = object(AuthzKind::SecretScope, scope.id);
        let ops = [
            TupleOp::Write(RelationTuple::workspace(
                AuthzKind::SecretScope,
                scope.id,
                ws,
            )),
            TupleOp::Write(RelationTuple::new(
                row.subject,
                grant_relation("MANAGE"),
                on,
            )),
        ];
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(scope)
    }

    /// Delete a scope with its key names and ACL (MANAGE).
    pub async fn delete_scope(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.core.guard("deleteSecretScope", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let scope = self.load_scope(uow.as_mut(), p, id).await?;
        g.check(
            "check secret_scope MANAGE",
            AuthzKind::SecretScope,
            scope.id,
        )
        .await?;
        let on = object(AuthzKind::SecretScope, scope.id);
        let mut ops = vec![TupleOp::Delete(RelationTuple::workspace(
            AuthzKind::SecretScope,
            scope.id,
            scope.workspace_id,
        ))];
        ops.extend(drop_acl(uow.as_mut(), SCOPES, scope.id, &on).await?);
        uow.workspace_objects().delete_scope(scope.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// Key names and update times (READ); values never leave the data plane.
    pub async fn list_secrets(&self, p: &Principal, id: &str) -> AppResult<Vec<(String, i64)>> {
        let g = self.core.guard("listSecrets", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let scope = self.load_scope(uow.as_mut(), p, id).await?;
        g.check("check secret_scope READ", AuthzKind::SecretScope, scope.id)
            .await?;
        uow.workspace_objects().secret_keys(scope.id).await
    }

    /// Connection.secret_options of connections the caller already
    /// resolved (getConnection, listConnections checked them): option
    /// names per data plane, never a value.
    pub async fn connection_secret_options(
        &self,
        p: &Principal,
        connections: &[Uuid],
    ) -> AppResult<Vec<ConnectionSecretOptions>> {
        if connections.is_empty() {
            return Ok(vec![]);
        }
        let mut uow = self.core.begin(p.tenant).await?;
        uow.workspace_objects()
            .connection_secret_options(connections)
            .await
    }
}
