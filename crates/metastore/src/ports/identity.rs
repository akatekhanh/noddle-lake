//! The phase-9 identity rows (migration 0016): users, service principals,
//! client secrets, roles, workspace assignments, personal access tokens,
//! compute policies, secret scopes and the ACL rows of those workspace
//! objects. Account-scoped rows (users, service principals, secrets,
//! roles) are visible to any unit of work of the account; workspace rows
//! carry their workspace.

use async_trait::async_trait;
use lake_kernel::application::AppResult;
use uuid::Uuid;

use crate::domain::account_admin::AccountAdmin;
use crate::domain::identity::{
    Assignment, ClientSecret, ObjectAclRow, PersonalToken, PolicyRecord, RoleGrant, ScimUser,
    SecretScope, ServicePrincipal,
};

/// Users, service principals and their secrets and roles.
#[async_trait]
pub trait IdentityRepository: Send {
    async fn users(&mut self) -> AppResult<Vec<ScimUser>>;
    async fn user(&mut self, id: Uuid) -> AppResult<Option<ScimUser>>;
    async fn user_by_name(&mut self, name: &str) -> AppResult<Option<ScimUser>>;
    /// Fails with AlreadyExists on a duplicate user name.
    async fn insert_user(&mut self, user: &ScimUser) -> AppResult<()>;
    async fn update_user(&mut self, user: &ScimUser) -> AppResult<()>;
    async fn delete_user(&mut self, id: Uuid) -> AppResult<()>;

    async fn service_principals(&mut self) -> AppResult<Vec<ServicePrincipal>>;
    async fn service_principal(&mut self, id: Uuid) -> AppResult<Option<ServicePrincipal>>;
    async fn sp_by_application(&mut self, app: Uuid) -> AppResult<Option<ServicePrincipal>>;
    async fn insert_sp(&mut self, sp: &ServicePrincipal) -> AppResult<()>;
    async fn update_sp(&mut self, sp: &ServicePrincipal) -> AppResult<()>;
    async fn delete_sp(&mut self, id: Uuid) -> AppResult<()>;

    async fn secrets(&mut self, sp: Uuid) -> AppResult<Vec<ClientSecret>>;
    async fn insert_secret(&mut self, secret: &ClientSecret) -> AppResult<()>;
    /// True when the secret existed.
    async fn delete_secret(&mut self, sp: Uuid, id: Uuid) -> AppResult<bool>;

    /// Roles on a group or service principal.
    async fn roles(&mut self, target: Uuid) -> AppResult<Vec<RoleGrant>>;
    /// Replace every role on `target`.
    async fn replace_roles(&mut self, target: Uuid, roles: &[RoleGrant]) -> AppResult<()>;

    /// Assignments of a workspace, by principal.
    async fn assignments(&mut self, workspace: Uuid) -> AppResult<Vec<Assignment>>;
    async fn put_assignment(&mut self, a: &Assignment) -> AppResult<()>;
    /// True when there was an assignment.
    async fn delete_assignment(&mut self, workspace: Uuid, principal: &str) -> AppResult<bool>;
    /// Whether the workspace has any assignment (before phase 9 none had).
    async fn has_assignments(&mut self, workspace: Uuid) -> AppResult<bool>;
}

/// Personal access tokens, compute policies, secret scopes and their ACLs.
#[async_trait]
pub trait WorkspaceObjectRepository: Send {
    /// Tokens of a workspace, of one owner when given.
    async fn tokens(
        &mut self,
        workspace: Uuid,
        owner: Option<&str>,
    ) -> AppResult<Vec<PersonalToken>>;
    async fn token(&mut self, id: Uuid) -> AppResult<Option<PersonalToken>>;
    async fn insert_token(&mut self, token: &PersonalToken) -> AppResult<()>;
    async fn delete_token(&mut self, id: Uuid) -> AppResult<()>;

    async fn policies(&mut self, workspace: Uuid) -> AppResult<Vec<PolicyRecord>>;
    async fn policy(&mut self, id: Uuid) -> AppResult<Option<PolicyRecord>>;
    /// Insert or replace; AlreadyExists on a duplicate name.
    async fn save_policy(&mut self, policy: &PolicyRecord) -> AppResult<()>;
    async fn delete_policy(&mut self, id: Uuid) -> AppResult<()>;

    async fn scopes(&mut self, workspace: Uuid) -> AppResult<Vec<SecretScope>>;
    async fn scope(&mut self, id: Uuid) -> AppResult<Option<SecretScope>>;
    /// AlreadyExists on a duplicate name in the workspace.
    async fn insert_scope(&mut self, scope: &SecretScope) -> AppResult<()>;
    async fn delete_scope(&mut self, id: Uuid) -> AppResult<()>;
    /// Key names of a scope's secrets (the values live in the data plane).
    async fn secret_keys(&mut self, scope: Uuid) -> AppResult<Vec<(String, i64)>>;
    /// Record a key the data plane stored (`updated_at`, epoch ms).
    async fn put_secret_key(&mut self, scope: Uuid, key: &str, updated_at: i64) -> AppResult<()>;
    /// Forget a key the data plane deleted.
    async fn delete_secret_key(&mut self, scope: Uuid, key: &str) -> AppResult<()>;
    /// Replace the names of a connection's secret options on one data
    /// plane (the values are there; `updated_at`, epoch ms, of every name).
    async fn replace_connection_secret_options(
        &mut self,
        (connection, data_plane): (Uuid, Uuid),
        names: &[String],
        updated_at: i64,
    ) -> AppResult<()>;
    /// The secret option names of these connections, per data plane.
    async fn connection_secret_options(
        &mut self,
        connections: &[Uuid],
    ) -> AppResult<Vec<ConnectionSecretOptions>>;

    /// ACL rows of one compute policy, secret scope or tokens object.
    async fn object_acl(&mut self, object_type: &str, id: Uuid) -> AppResult<Vec<ObjectAclRow>>;
    async fn add_object_acl(&mut self, row: &ObjectAclRow) -> AppResult<bool>;
    async fn remove_object_acl(&mut self, row: &ObjectAclRow) -> AppResult<bool>;
}

/// Where putConnectionSecrets stored a connection's secret options
/// (openapi Connection.secret_options): names only, per data plane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionSecretOptions {
    pub connection_id: Uuid,
    pub data_plane_id: Uuid,
    pub names: Vec<String>,
    /// Epoch ms of the last put on that plane.
    pub updated_at: i64,
}

/// A deleted secret scope's or connection's namespace (`scope-<id>`,
/// `connection-<id>`), for the data plane to remove its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretTombstone {
    pub seq: i64,
    pub namespace: String,
}

/// The tombstones of every account (migration 0021, role lake_scheduler):
/// read by the query gateways' sweep through their channel.
#[async_trait]
pub trait SecretTombstones: Send + Sync {
    /// Up to `limit` tombstones after `after`, oldest first; of `account`
    /// only when given.
    async fn after(
        &self,
        after: i64,
        account: Option<Uuid>,
        limit: usize,
    ) -> AppResult<Vec<SecretTombstone>>;
}

/// Holders of the account_admin role (migration 0023, AC-ID-03). A removed
/// holder keeps its row (marked removed), so a configured admin someone
/// removed is not given the role again at the next start.
#[async_trait]
pub trait AccountAdminRepository: Send {
    /// The current holders, oldest first.
    async fn account_admins(&mut self) -> AppResult<Vec<AccountAdmin>>;
    /// Serialise role changes of the account until the unit of work ends,
    /// so two removals cannot both pass the last-admin rule.
    async fn lock_account_admins(&mut self) -> AppResult<()>;
    /// Give the role (again); false when it was already held.
    async fn add_account_admin(&mut self, admin: &AccountAdmin, by: &str) -> AppResult<bool>;
    /// Take the role away, keeping the row; false when it was not held.
    async fn remove_account_admin(&mut self, admin: &AccountAdmin, by: &str) -> AppResult<bool>;
    /// Record configured admins that were never recorded (removed ones stay
    /// removed); returns those of `admins` that hold the role now.
    async fn seed_account_admins(
        &mut self,
        admins: &[AccountAdmin],
        by: &str,
    ) -> AppResult<Vec<AccountAdmin>>;
}
