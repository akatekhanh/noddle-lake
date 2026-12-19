//! In-memory IdentityRepository and WorkspaceObjectRepository (0016).

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use crate::domain::identity::{
    Assignment, ClientSecret, ObjectAclRow, PersonalToken, PolicyRecord, RoleGrant, ScimUser,
    SecretScope, ServicePrincipal,
};
use crate::ports::{
    ConnectionSecretOptions, IdentityRepository, SecretTombstone, SecretTombstones,
    WorkspaceObjectRepository,
};
use lake_kernel::application::{AppError, AppResult};

#[derive(Clone, Default)]
pub struct IdentityRows {
    pub users: Vec<ScimUser>,
    pub sps: Vec<ServicePrincipal>,
    pub secrets: Vec<ClientSecret>,
    pub roles: Vec<RoleGrant>,
    pub assignments: Vec<Assignment>,
    pub tokens: Vec<PersonalToken>,
    pub policies: Vec<PolicyRecord>,
    pub scopes: Vec<SecretScope>,
    pub keys: Vec<(Uuid, String, i64)>,
    pub acl: Vec<ObjectAclRow>,
    /// (connection, data plane, option name, updated_at)
    pub connection_options: Vec<(Uuid, Uuid, String, i64)>,
    /// (seq, account, namespace): what migration 0021's triggers record.
    pub tombstones: Vec<(i64, Uuid, String)>,
    /// (account, holder, still held): migration 0023's rows.
    pub account_admins: Vec<(Uuid, crate::domain::account_admin::AccountAdmin, bool)>,
    /// (user, issuer, subject): migration 0036's subject bindings.
    pub logins: Vec<(Uuid, String, String)>,
}

fn dup() -> AppError {
    AppError::AlreadyExists("ALREADY_EXISTS: duplicate".into())
}

impl MemUow {
    fn ids(&mut self) -> &mut IdentityRows {
        &mut self.work.phase9.identity
    }

    /// A deleted scope's or connection's namespace (the 0021 trigger).
    pub(super) fn bury(&mut self, namespace: String) {
        let account = self.tenant.account_id;
        let graves = &mut self.ids().tombstones;
        let seq = graves.last().map_or(1, |g| g.0 + 1);
        graves.push((seq, account, namespace));
    }
}

/// SecretTombstones over the fakes' committed tombstones.
pub struct MemTombstones(pub std::sync::Arc<std::sync::Mutex<super::Mem>>);

#[async_trait]
impl SecretTombstones for MemTombstones {
    async fn after(
        &self,
        after: i64,
        account: Option<Uuid>,
        limit: usize,
    ) -> AppResult<Vec<SecretTombstone>> {
        let mem = self.0.lock().unwrap();
        Ok(mem
            .phase9
            .identity
            .tombstones
            .iter()
            .filter(|(seq, acc, _)| *seq > after && account.is_none_or(|a| a == *acc))
            .take(limit)
            .map(|(seq, _, namespace)| SecretTombstone {
                seq: *seq,
                namespace: namespace.clone(),
            })
            .collect())
    }
}

#[async_trait]
impl IdentityRepository for MemUow {
    async fn users(&mut self) -> AppResult<Vec<ScimUser>> {
        let mut out = self.ids().users.clone();
        out.sort_by(|a, b| a.user_name.cmp(&b.user_name));
        Ok(out)
    }
    async fn user(&mut self, id: Uuid) -> AppResult<Option<ScimUser>> {
        Ok(self.ids().users.iter().find(|u| u.id == id).cloned())
    }
    async fn user_by_name(&mut self, name: &str) -> AppResult<Option<ScimUser>> {
        Ok(self
            .ids()
            .users
            .iter()
            .find(|u| u.user_name == name)
            .cloned())
    }
    async fn insert_user(&mut self, user: &ScimUser) -> AppResult<()> {
        if self
            .ids()
            .users
            .iter()
            .any(|u| u.user_name == user.user_name)
        {
            return Err(dup());
        }
        self.ids().users.push(user.clone());
        Ok(())
    }
    async fn update_user(&mut self, user: &ScimUser) -> AppResult<()> {
        if let Some(u) = self.ids().users.iter_mut().find(|u| u.id == user.id) {
            *u = user.clone();
        }
        Ok(())
    }
    async fn delete_user(&mut self, id: Uuid) -> AppResult<()> {
        self.ids().users.retain(|u| u.id != id);
        self.ids().logins.retain(|(u, _, _)| *u != id);
        Ok(())
    }
    async fn service_principals(&mut self) -> AppResult<Vec<ServicePrincipal>> {
        Ok(self.ids().sps.clone())
    }
    async fn service_principal(&mut self, id: Uuid) -> AppResult<Option<ServicePrincipal>> {
        Ok(self.ids().sps.iter().find(|s| s.id == id).cloned())
    }
    async fn sp_by_application(&mut self, app: Uuid) -> AppResult<Option<ServicePrincipal>> {
        Ok(self
            .ids()
            .sps
            .iter()
            .find(|s| s.application_id == app)
            .cloned())
    }
    async fn insert_sp(&mut self, sp: &ServicePrincipal) -> AppResult<()> {
        self.ids().sps.push(sp.clone());
        Ok(())
    }
    async fn update_sp(&mut self, sp: &ServicePrincipal) -> AppResult<()> {
        if let Some(s) = self.ids().sps.iter_mut().find(|s| s.id == sp.id) {
            *s = sp.clone();
        }
        Ok(())
    }
    async fn delete_sp(&mut self, id: Uuid) -> AppResult<()> {
        self.ids().sps.retain(|s| s.id != id);
        self.ids().secrets.retain(|s| s.sp_id != id);
        Ok(())
    }
    async fn secrets(&mut self, sp: Uuid) -> AppResult<Vec<ClientSecret>> {
        Ok(self
            .ids()
            .secrets
            .iter()
            .filter(|s| s.sp_id == sp)
            .cloned()
            .collect())
    }
    async fn insert_secret(&mut self, secret: &ClientSecret) -> AppResult<()> {
        self.ids().secrets.push(secret.clone());
        Ok(())
    }
    async fn delete_secret(&mut self, sp: Uuid, id: Uuid) -> AppResult<bool> {
        let before = self.ids().secrets.len();
        self.ids()
            .secrets
            .retain(|s| !(s.sp_id == sp && s.id == id));
        Ok(self.ids().secrets.len() < before)
    }
    async fn roles(&mut self, target: Uuid) -> AppResult<Vec<RoleGrant>> {
        Ok(self
            .ids()
            .roles
            .iter()
            .filter(|r| r.target == target)
            .cloned()
            .collect())
    }
    async fn replace_roles(&mut self, target: Uuid, roles: &[RoleGrant]) -> AppResult<()> {
        self.ids().roles.retain(|r| r.target != target);
        self.ids().roles.extend(roles.iter().cloned());
        Ok(())
    }
    async fn assignments(&mut self, workspace: Uuid) -> AppResult<Vec<Assignment>> {
        let mut out: Vec<Assignment> = self
            .ids()
            .assignments
            .iter()
            .filter(|a| a.workspace_id == workspace)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.principal.cmp(&b.principal));
        Ok(out)
    }
    async fn put_assignment(&mut self, a: &Assignment) -> AppResult<()> {
        let rows = &mut self.ids().assignments;
        rows.retain(|r| !(r.workspace_id == a.workspace_id && r.principal == a.principal));
        rows.push(a.clone());
        Ok(())
    }
    async fn delete_assignment(&mut self, workspace: Uuid, principal: &str) -> AppResult<bool> {
        let rows = &mut self.ids().assignments;
        let before = rows.len();
        rows.retain(|r| !(r.workspace_id == workspace && r.principal == principal));
        Ok(rows.len() < before)
    }
    async fn has_assignments(&mut self, workspace: Uuid) -> AppResult<bool> {
        Ok(self
            .ids()
            .assignments
            .iter()
            .any(|a| a.workspace_id == workspace))
    }
}

#[async_trait]
impl WorkspaceObjectRepository for MemUow {
    async fn tokens(
        &mut self,
        workspace: Uuid,
        owner: Option<&str>,
    ) -> AppResult<Vec<PersonalToken>> {
        Ok(self
            .ids()
            .tokens
            .iter()
            .filter(|t| t.workspace_id == workspace && owner.is_none_or(|o| t.owner == o))
            .cloned()
            .collect())
    }
    async fn token(&mut self, id: Uuid) -> AppResult<Option<PersonalToken>> {
        Ok(self.ids().tokens.iter().find(|t| t.id == id).cloned())
    }
    async fn insert_token(&mut self, token: &PersonalToken) -> AppResult<()> {
        self.ids().tokens.push(token.clone());
        Ok(())
    }
    async fn delete_token(&mut self, id: Uuid) -> AppResult<()> {
        self.ids().tokens.retain(|t| t.id != id);
        Ok(())
    }
    async fn policies(&mut self, workspace: Uuid) -> AppResult<Vec<PolicyRecord>> {
        Ok(self
            .ids()
            .policies
            .iter()
            .filter(|p| p.workspace_id == workspace)
            .cloned()
            .collect())
    }
    async fn policy(&mut self, id: Uuid) -> AppResult<Option<PolicyRecord>> {
        Ok(self.ids().policies.iter().find(|p| p.id == id).cloned())
    }
    async fn save_policy(&mut self, policy: &PolicyRecord) -> AppResult<()> {
        let rows = &mut self.ids().policies;
        if rows.iter().any(|p| {
            p.id != policy.id && p.workspace_id == policy.workspace_id && p.name == policy.name
        }) {
            return Err(dup());
        }
        rows.retain(|p| p.id != policy.id);
        rows.push(policy.clone());
        Ok(())
    }
    async fn delete_policy(&mut self, id: Uuid) -> AppResult<()> {
        self.ids().policies.retain(|p| p.id != id);
        Ok(())
    }
    async fn scopes(&mut self, workspace: Uuid) -> AppResult<Vec<SecretScope>> {
        Ok(self
            .ids()
            .scopes
            .iter()
            .filter(|s| s.workspace_id == workspace)
            .cloned()
            .collect())
    }
    async fn scope(&mut self, id: Uuid) -> AppResult<Option<SecretScope>> {
        Ok(self.ids().scopes.iter().find(|s| s.id == id).cloned())
    }
    async fn insert_scope(&mut self, scope: &SecretScope) -> AppResult<()> {
        let rows = &mut self.ids().scopes;
        if rows
            .iter()
            .any(|s| s.workspace_id == scope.workspace_id && s.name == scope.name)
        {
            return Err(dup());
        }
        rows.push(scope.clone());
        Ok(())
    }
    async fn delete_scope(&mut self, id: Uuid) -> AppResult<()> {
        if self.ids().scopes.iter().any(|s| s.id == id) {
            self.bury(format!("scope-{id}"));
        }
        self.ids().scopes.retain(|s| s.id != id);
        self.ids().keys.retain(|k| k.0 != id);
        Ok(())
    }
    async fn secret_keys(&mut self, scope: Uuid) -> AppResult<Vec<(String, i64)>> {
        Ok(self
            .ids()
            .keys
            .iter()
            .filter(|k| k.0 == scope)
            .map(|k| (k.1.clone(), k.2))
            .collect())
    }
    async fn put_secret_key(&mut self, scope: Uuid, key: &str, updated_at: i64) -> AppResult<()> {
        let keys = &mut self.ids().keys;
        keys.retain(|k| !(k.0 == scope && k.1 == key));
        keys.push((scope, key.to_string(), updated_at));
        Ok(())
    }
    async fn delete_secret_key(&mut self, scope: Uuid, key: &str) -> AppResult<()> {
        self.ids().keys.retain(|k| !(k.0 == scope && k.1 == key));
        Ok(())
    }
    async fn replace_connection_secret_options(
        &mut self,
        (connection, plane): (Uuid, Uuid),
        names: &[String],
        updated_at: i64,
    ) -> AppResult<()> {
        let rows = &mut self.ids().connection_options;
        rows.retain(|r| (r.0, r.1) != (connection, plane));
        rows.extend(
            names
                .iter()
                .map(|n| (connection, plane, n.clone(), updated_at)),
        );
        Ok(())
    }
    async fn connection_secret_options(
        &mut self,
        connections: &[Uuid],
    ) -> AppResult<Vec<ConnectionSecretOptions>> {
        let mut out: Vec<ConnectionSecretOptions> = vec![];
        let mut rows = self.ids().connection_options.clone();
        rows.sort();
        for (connection_id, data_plane_id, name, at) in rows {
            if !connections.contains(&connection_id) {
                continue;
            }
            match out.last_mut() {
                Some(e) if (e.connection_id, e.data_plane_id) == (connection_id, data_plane_id) => {
                    e.names.push(name);
                    e.updated_at = e.updated_at.max(at);
                }
                _ => out.push(ConnectionSecretOptions {
                    connection_id,
                    data_plane_id,
                    names: vec![name],
                    updated_at: at,
                }),
            }
        }
        Ok(out)
    }
    async fn object_acl(&mut self, object_type: &str, id: Uuid) -> AppResult<Vec<ObjectAclRow>> {
        Ok(self
            .ids()
            .acl
            .iter()
            .filter(|r| r.object_type == object_type && r.object_id == id)
            .cloned()
            .collect())
    }
    async fn add_object_acl(&mut self, row: &ObjectAclRow) -> AppResult<bool> {
        let same = |r: &ObjectAclRow| {
            r.object_type == row.object_type
                && r.object_id == row.object_id
                && r.principal == row.principal
                && r.level == row.level
        };
        if self.ids().acl.iter().any(same) {
            return Ok(false);
        }
        self.ids().acl.push(row.clone());
        Ok(true)
    }
    async fn remove_object_acl(&mut self, row: &ObjectAclRow) -> AppResult<bool> {
        let before = self.ids().acl.len();
        self.ids().acl.retain(|r| {
            !(r.object_type == row.object_type
                && r.object_id == row.object_id
                && r.principal == row.principal
                && r.level == row.level)
        });
        Ok(self.ids().acl.len() < before)
    }
}
