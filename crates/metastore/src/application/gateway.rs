//! The query gateway's channel into the control plane (phase 8). The gateway
//! runs statements and issues database logins in the data plane; for each it
//! asks the control plane, with the caller's data token, for what only the
//! control plane knows:
//!
//! - a warehouse session: the principal's name, the warehouse (started when
//!   stopped), and a short-lived catalog token acting for the principal as an
//!   internal caller, so every table load is checked (USE CATALOG, USE
//!   SCHEMA, SELECT) and a table whose policies are not inert for the caller
//!   is refused (AC-WH-01);
//! - a database session: the instance behind a name, its state and capacity.
//!
//! Neither carries rows, statement text or a Postgres secret. These calls are
//! not openapi operations; CAN_USE is checked here again, as the gateway did.
//!
//! Secrets: the data plane reports the key names it stored for a scope or
//! a connection (never a value), and reads the tombstones of deleted scopes
//! and connections so it can remove their values.

use std::sync::Arc;

use chrono::Duration;
use uuid::Uuid;

use super::Core;
use crate::domain::JobTokenClaims;
use crate::domain::compute::{Compute, ComputeKind, ComputeState, RunMode};
use crate::domain::tenancy::Engine;
use crate::ports::{SecretTombstone, UnitOfWork};
use lake_catalog::application::objects::resolve_object;
use lake_catalog::domain::SecurableKind;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple, Tenant};
use lake_kernel::ports::Consistency;

/// Who a data token names, as the gateway channel resolved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenCaller {
    pub tenant: Tenant,
    pub principal_id: Uuid,
    /// The data token's expiry, unix seconds.
    pub expires_at: i64,
}

/// A warehouse as the gateway needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarehouseView {
    pub id: Uuid,
    pub name: String,
    pub kind: &'static str,
    pub engine: &'static str,
    pub state: &'static str,
    pub threads: Option<u32>,
    pub memory_gb: Option<u32>,
}

/// `catalog_token` is secret.
#[derive(Clone, PartialEq, Eq)]
pub struct WarehouseSession {
    pub principal: String,
    pub warehouse: WarehouseView,
    pub catalog_token: String,
}

impl std::fmt::Debug for WarehouseSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WarehouseSession")
            .field("principal", &self.principal)
            .field("warehouse", &self.warehouse)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseSession {
    pub principal: String,
    pub instance_id: Uuid,
    pub database: String,
    pub state: &'static str,
    pub capacity: String,
}

#[derive(Clone)]
pub struct GatewayService {
    pub(super) core: Arc<Core>,
}

const NO_USE_WAREHOUSE: &str = "PERMISSION_DENIED: you do not have CAN_USE on this warehouse.";
const NO_USE_INSTANCE: &str =
    "PERMISSION_DENIED: you do not have CAN_USE on this database instance.";

fn view(c: &Compute) -> WarehouseView {
    WarehouseView {
        id: c.id,
        name: c.name.clone(),
        kind: c.kind.as_str(),
        engine: c.engine.as_str(),
        state: c.state.as_str(),
        threads: c.size.map(|s| s.threads()),
        memory_gb: c.size.map(|s| s.memory_gb()),
    }
}

/// Only managed DuckDB SQL warehouses run gateway statements.
fn check_warehouse(c: &Compute) -> AppResult<()> {
    if c.kind != ComputeKind::SqlWarehouse
        || c.engine != Engine::Duckdb
        || c.run_mode != RunMode::Managed
    {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {} is not a managed DuckDB SQL warehouse",
            c.name
        )));
    }
    Ok(())
}

impl GatewayService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        GatewayService { core }
    }

    /// The token's principal name: recorded when its data token was minted.
    pub(super) async fn principal(
        &self,
        uow: &mut dyn UnitOfWork,
        caller: &TokenCaller,
    ) -> AppResult<String> {
        uow.principals()
            .name_of(caller.principal_id)
            .await?
            .ok_or_else(|| {
                AppError::Unauthenticated("the data token names an unknown principal".into())
            })
    }

    async fn can_use(
        &self,
        tenant: Tenant,
        name: &str,
        kind: AuthzKind,
        id: Uuid,
    ) -> AppResult<bool> {
        let tuple = RelationTuple::new(user(name), "can_use", object(kind, id));
        let context = [RelationTuple::caller(name, tenant.workspace_id)];
        self.core
            .deps
            .authorizer
            .check(
                tenant.account_id,
                &tuple,
                &context,
                Consistency::HigherConsistency,
            )
            .await
    }

    /// A catalog token for `principal`, living no longer than the data token.
    fn catalog_token(
        &self,
        caller: &TokenCaller,
        principal: &str,
        statement: Uuid,
    ) -> AppResult<String> {
        let ttl = Duration::seconds(self.core.deps.settings.job_token_ttl_secs.max(60));
        let exp = (self.core.now() + ttl).timestamp().min(caller.expires_at);
        let claims = JobTokenClaims::new(principal, caller.tenant, statement, exp);
        Ok(format!("job:{}", self.core.deps.tokens.sign_job(&claims)?))
    }

    /// The warehouse for one statement, started when stopped.
    pub async fn warehouse_session(
        &self,
        caller: TokenCaller,
        warehouse: Uuid,
        statement: Uuid,
    ) -> AppResult<WarehouseSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = self.principal(uow.as_mut(), &caller).await?;
        let mut compute = uow
            .computes()
            .get(warehouse)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::Compute, warehouse))?;
        if !self
            .can_use(caller.tenant, &principal, AuthzKind::Compute, compute.id)
            .await?
        {
            return Err(AppError::PermissionDenied(NO_USE_WAREHOUSE.into()));
        }
        check_warehouse(&compute)?;
        if matches!(compute.state, ComputeState::Stopped | ComputeState::Error) {
            super::compute::caps::admit_start(&self.core, caller.tenant.account_id, &compute)
                .await?;
            let from = [ComputeState::Stopped, ComputeState::Error];
            let message = "started for a statement";
            if uow
                .computes()
                .set_state(compute.id, &from, ComputeState::Starting, message)
                .await?
            {
                compute.state = ComputeState::Starting;
            }
            self.core.commit(uow, caller.tenant).await?;
        }
        Ok(WarehouseSession {
            catalog_token: self.catalog_token(&caller, &principal, statement)?,
            warehouse: view(&compute),
            principal,
        })
    }

    /// The instance named `name` in the token's workspace.
    pub async fn database_session(
        &self,
        caller: TokenCaller,
        name: &str,
    ) -> AppResult<DatabaseSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = self.principal(uow.as_mut(), &caller).await?;
        let instance = uow
            .oltp()
            .instance_by_name(name)
            .await?
            .ok_or_else(|| AppError::not_found(Missing::DatabaseInstance, name))?;
        let kind = AuthzKind::DatabaseInstance;
        if !self
            .can_use(caller.tenant, &principal, kind, instance.id)
            .await?
        {
            return Err(AppError::PermissionDenied(NO_USE_INSTANCE.into()));
        }
        Ok(DatabaseSession {
            principal,
            instance_id: instance.id,
            database: instance.database(),
            state: instance.state.as_str(),
            capacity: instance.capacity,
        })
    }
}

const NO_WRITE_SCOPE: &str = "PERMISSION_DENIED: you do not have WRITE on this secret scope.";

/// `[A-Za-z0-9_.-]{1,128}`, the Databricks secret key rule.
pub fn check_secret_key(key: &str) -> AppResult<()> {
    let ok = !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        return Ok(());
    }
    Err(AppError::invalid(
        "INVALID_PARAMETER_VALUE: a secret key is 1 to 128 letters, digits, '_', '-' or '.'",
    ))
}

impl GatewayService {
    /// A secret the data plane stored (`updated_at` epoch ms) or deleted
    /// (None) in a scope of the token's workspace: the control plane keeps
    /// the key name and time only, for listSecrets (workspace_objects
    /// secret_scope). WRITE is checked here again, as the gateway did.
    pub async fn record_secret_key(
        &self,
        caller: TokenCaller,
        scope: Uuid,
        key: &str,
        updated_at: Option<i64>,
    ) -> AppResult<()> {
        check_secret_key(key)?;
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = self.principal(uow.as_mut(), &caller).await?;
        let found = uow.workspace_objects().scope(scope).await?;
        let Some(scope) = found.filter(|s| s.workspace_id == caller.tenant.workspace_id) else {
            return Err(AppError::not_found(Missing::Object("secret_scope"), scope));
        };
        let tuple = RelationTuple::new(
            user(&principal),
            "can_write",
            object(AuthzKind::SecretScope, scope.id),
        );
        let context = [RelationTuple::caller(
            &principal,
            caller.tenant.workspace_id,
        )];
        let allowed = self
            .core
            .deps
            .authorizer
            .check(
                caller.tenant.account_id,
                &tuple,
                &context,
                Consistency::HigherConsistency,
            )
            .await?;
        if !allowed {
            return Err(AppError::PermissionDenied(NO_WRITE_SCOPE.into()));
        }
        let keys = uow.workspace_objects();
        match updated_at {
            Some(at) => keys.put_secret_key(scope.id, key, at).await?,
            None => keys.delete_secret_key(scope.id, key).await?,
        }
        self.core.commit(uow, caller.tenant).await
    }
}

const NO_MANAGE_CONNECTION: &str = "PERMISSION_DENIED: you do not have MANAGE on this connection.";
/// Most secret options one connection keeps (the gateway's limit too).
pub const MAX_CONNECTION_OPTIONS: usize = 32;
/// Most tombstones one `deleted-secrets` page carries.
pub const TOMBSTONE_PAGE: usize = 500;

impl GatewayService {
    /// putConnectionSecrets' control-plane half: the connection `name` of
    /// the token's metastore, after MANAGE (x-authz check connection
    /// MANAGE); records the option names and the time (epoch ms) for the
    /// calling workspace's data plane, never a value. Returns the connection's id, the data plane's namespace.
    pub async fn record_connection_secrets(
        &self,
        caller: TokenCaller,
        name: &str,
        keys: &[String],
        updated_at: i64,
    ) -> AppResult<Uuid> {
        if keys.len() > MAX_CONNECTION_OPTIONS {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: a connection keeps at most 32 secret options",
            ));
        }
        for key in keys {
            check_secret_key(key)?;
        }
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = self.principal(uow.as_mut(), &caller).await?;
        let kind = SecurableKind::Connection;
        let (connection, _) = resolve_object(uow.as_mut(), kind, name).await?;
        let on = object(AuthzKind::Connection, connection.id);
        let tuple = RelationTuple::new(user(&principal), "can_manage", on);
        let context = [RelationTuple::caller(
            &principal,
            caller.tenant.workspace_id,
        )];
        let consistency = Consistency::HigherConsistency;
        let authorizer = &self.core.deps.authorizer;
        let account = caller.tenant.account_id;
        if !authorizer
            .check(account, &tuple, &context, consistency)
            .await?
        {
            return Err(AppError::PermissionDenied(NO_MANAGE_CONNECTION.into()));
        }
        // Recorded per data plane: the plane of the calling workspace,
        // whose gateway holds the values (Connection.secret_options).
        let plane = (uow.workspaces().by_id(caller.tenant.workspace_id).await?)
            .and_then(|w| w.data_plane_id)
            .unwrap_or_else(crate::domain::data_plane::managed_plane_id);
        uow.workspace_objects()
            .replace_connection_secret_options((connection.id, plane), keys, updated_at)
            .await?;
        self.core.commit(uow, caller.tenant).await?;
        Ok(connection.id)
    }

    /// Deleted scopes and connections after `after` (of `account` when
    /// the gateway serves one), for the data plane to remove their values.
    pub async fn deleted_secrets(
        &self,
        after: i64,
        account: Option<Uuid>,
    ) -> AppResult<Vec<SecretTombstone>> {
        self.core
            .deps
            .secret_tombstones
            .after(after.max(0), account, TOMBSTONE_PAGE)
            .await
    }
}
