//! A workspace's AI function defaults (business-spec ai.ai_functions,
//! phase 14): which serving endpoint each SQL task function calls. Every
//! member reads them, a WORKSPACE_ADMIN replaces them, and the query
//! gateway reads them for the workspace of a caller's data token. Endpoint
//! names only (M1); setting a default grants nothing, each caller still
//! needs CAN_QUERY on the endpoint (checked by the AI gateway).

use std::sync::Arc;

use super::Core;
use super::gateway::TokenCaller;
use super::workspaces;
use crate::domain::ai_functions::{AiFunctionDefaults, AiFunctionSettings};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

#[derive(Clone)]
pub struct AiFunctionService {
    core: Arc<Core>,
}

impl AiFunctionService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        AiFunctionService { core }
    }

    /// The workspace behind `id` (NOT_FOUND otherwise), as the tenant its
    /// rows live under.
    async fn workspace(&self, p: &Principal, id: &str) -> AppResult<Tenant> {
        let mut uow = self.core.begin(p.tenant).await?;
        let ws = workspaces::load(uow.as_mut(), id).await?;
        Ok(Tenant {
            account_id: p.tenant.account_id,
            workspace_id: ws.id,
        })
    }

    /// getAiFunctionSettings: the defaults, all unset when none were set.
    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<AiFunctionSettings> {
        let g = self.core.guard("getAiFunctionSettings", p).await?;
        let tenant = self.workspace(p, id).await?;
        g.check(
            "check workspace MEMBER",
            AuthzKind::Workspace,
            tenant.workspace_id,
        )
        .await?;
        let mut uow = self.core.begin(tenant).await?;
        Ok(uow
            .ai_functions()
            .ai_function_settings()
            .await?
            .unwrap_or_default())
    }

    /// updateAiFunctionSettings: replace the defaults. Keys must be task
    /// functions and every named endpoint a serving endpoint of the
    /// workspace; an empty name means no default.
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        req: AiFunctionDefaults,
    ) -> AppResult<AiFunctionSettings> {
        let g = self.core.guard("updateAiFunctionSettings", p).await?;
        let tenant = self.workspace(p, id).await?;
        g.check(
            "check workspace WORKSPACE_ADMIN",
            AuthzKind::Workspace,
            tenant.workspace_id,
        )
        .await?;
        let defaults = req.normalized()?;
        let mut uow = self.core.begin(tenant).await?;
        for name in defaults.endpoint_names() {
            if uow.ai().endpoint_by_name(name).await?.is_none() {
                return Err(AppError::not_found(
                    Missing::Object("serving endpoint"),
                    name,
                ));
            }
        }
        let settings = AiFunctionSettings {
            defaults,
            updated_by: Some(p.name.clone()),
            updated_at: Some(self.core.now()),
        };
        uow.ai_functions()
            .put_ai_function_settings(&settings)
            .await?;
        self.core.commit(uow, tenant).await?;
        Ok(settings)
    }

    /// The query gateway's channel: the defaults of the data token's
    /// workspace. A data token is issued to workspace members only, so a
    /// valid caller is all this asks.
    pub async fn for_gateway(&self, caller: TokenCaller) -> AppResult<AiFunctionDefaults> {
        let mut uow = self.core.begin(caller.tenant).await?;
        known(uow.principals().name_of(caller.principal_id).await?)?;
        Ok(uow
            .ai_functions()
            .ai_function_settings()
            .await?
            .unwrap_or_default()
            .defaults)
    }
}

fn known(name: Option<String>) -> AppResult<String> {
    name.ok_or_else(|| {
        AppError::Unauthenticated("the data token names an unknown principal".into())
    })
}
