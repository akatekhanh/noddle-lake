//! One account at work, for the phase 6-10 mode matrix (architecture
//! rollout.phase_6..phase_10 name saas, hybrid and byoc): the account, a
//! workspace on its data plane with the test's members, the plane's agent
//! and the plane's query and AI gateways.
//!
//! - saas: a new saas account on the e2e metastore; agent-1 of the managed
//!   plane and the main plane's gateways (`gateway`).
//! - hybrid: a new hybrid account with its own customer data plane - a
//!   per-site agent identity with a loopback catalog proxy on a fixed free
//!   port, and gateways pinned to the account that attach the catalog
//!   through that proxy (the control plane holds no storage key for it).
//! - byoc: the binary's dedicated deployment (`byoc`), a new workspace in
//!   its account, its agent and its gateways.
//!
//! A site keeps its agent and (hybrid) gateways running until dropped. Only
//! one site's agent may run at a time in a binary (`exclusive`).

use super::agent::{AgentProcess, AgentSpec};
use super::byoc::{Deployment, deployment};
use super::database;
use super::env::Env;
use super::gateway;
use super::keys::run_agent;
use super::phase5::{register_plane, run_sql_ok};
use super::plane::{GatewaySpec, PlaneDirs, PlaneGateways, free_port, start_gateways};
use super::tenancy::{FIRST_ADMIN, PRODUCTS, Tenant, workspace_name};
use super::{Sandbox, Stack};
use crate::clients::metastore::Api;
use anyhow::{Context, Result};
use serde_json::Value;
use std::sync::atomic::{AtomicU32, Ordering};

/// The account mode a site runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteMode {
    Saas,
    Hybrid,
    Byoc,
}

impl SiteMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SiteMode::Saas => "saas",
            SiteMode::Hybrid => "hybrid",
            SiteMode::Byoc => "byoc",
        }
    }
}

/// What a new site's account looks like (byoc: the deployment's account
/// is shared by the binary, so only `members` applies there).
#[derive(Clone, Debug, Default)]
pub struct SiteOptions {
    pub quotas: Option<Value>,
    /// None: both products.
    pub products: Option<Vec<&'static str>>,
    /// MEMBERs of the site's workspace besides the first admin.
    pub members: Vec<String>,
}

pub struct Site {
    pub mode: SiteMode,
    /// The account as the metastore serving it knows it.
    pub tenant: Tenant,
    pub workspace: String,
    pub workspace_id: String,
    /// Base URLs of the plane's gateways.
    pub gateway: String,
    pub ai_gateway: String,
    pub dirs: PlaneDirs,
    /// Control-plane databases that must never hold data-plane content.
    pub control_dbs: Vec<String>,
    pub agent: AgentProcess,
    /// The agent's identity (the job's claimed_by).
    pub agent_id: String,
    _gateways: Option<PlaneGateways>,
    /// A hybrid plane's directory, removed with the site.
    owned_dir: bool,
}

impl Drop for Site {
    fn drop(&mut self) {
        if self.owned_dir {
            let _ = std::fs::remove_dir_all(&self.dirs.root);
        }
    }
}

impl Site {
    /// Opens a site in `mode` (see the module docs).
    pub async fn open(stack: &Stack, mode: SiteMode, opts: SiteOptions) -> Result<Site> {
        match mode {
            SiteMode::Saas => saas(stack, opts).await,
            SiteMode::Hybrid => hybrid(stack, opts).await,
            SiteMode::Byoc => byoc(opts).await,
        }
    }

    /// `dev:<name>@<account>/<site workspace>`.
    pub fn user(&self, name: &str) -> Api {
        self.tenant.user_in(name, &self.workspace)
    }

    /// The account's first admin, acting in the site's workspace.
    pub fn admin(&self) -> Api {
        self.user(FIRST_ADMIN)
    }

    /// A new catalog with schema `s1`; `user` gets what a job needs.
    pub async fn sandbox(&self, user: &str, extra: &[&str]) -> Result<Sandbox> {
        self.tenant.sandbox(user, extra).await
    }

    /// Makes `name` a MEMBER of the site's workspace.
    pub async fn add_member(&self, name: &str) -> Result<()> {
        self.tenant
            .admin()
            .add_workspace_roles(&self.workspace_id, name, &["MEMBER"])
            .await?;
        Ok(())
    }

    /// Runs `sql` as `user` in `catalog`; fails unless the job succeeded.
    pub async fn sql_ok(&self, user: &str, catalog: &str, sql: &str) -> Result<Value> {
        run_sql_ok(&self.user(user), catalog, sql).await
    }

    /// A data token of `user` for the site's workspace.
    pub async fn data_token(&self, user: &str) -> Result<String> {
        let t = self.user(user).data_token().await?;
        Ok(t["token"].as_str().context("data token")?.to_string())
    }
}

async fn workspace(
    tenant: &Tenant,
    plane: Option<&str>,
    opts: &SiteOptions,
) -> Result<(String, String)> {
    let name = workspace_name("e2esite");
    let members: Vec<&str> = opts.members.iter().map(String::as_str).collect();
    let id = tenant.workspace(&name, plane, &members).await?;
    Ok((name, id))
}

async fn saas(stack: &Stack, opts: SiteOptions) -> Result<Site> {
    let products = opts.products.clone().unwrap_or(PRODUCTS.to_vec());
    let tenant = stack
        .create_account_with("saas", opts.quotas.clone(), &products)
        .await?;
    let (ws, ws_id) = workspace(&tenant, None, &opts).await?;
    let agent = AgentProcess::start("agent-1")?;
    Ok(Site {
        mode: SiteMode::Saas,
        workspace: ws,
        workspace_id: ws_id,
        gateway: gateway::url()?,
        ai_gateway: gateway::ai_url()?,
        dirs: gateway::main_dirs()?,
        control_dbs: vec![database::url(&Env::load())?],
        agent,
        agent_id: "agent-1".into(),
        tenant,
        _gateways: None,
        owned_dir: false,
    })
}

/// A per-site agent identity: `agent-e2e-<run>-site<n>`.
fn site_identity() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    run_agent(&format!("site{}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

async fn hybrid(stack: &Stack, opts: SiteOptions) -> Result<Site> {
    let products = opts.products.clone().unwrap_or(PRODUCTS.to_vec());
    let tenant = stack
        .create_account_with("hybrid", opts.quotas.clone(), &products)
        .await?;
    let identity = site_identity();
    let plane = register_plane(&tenant, &identity).await?;
    let (ws, ws_id) = workspace(&tenant, Some(&plane), &opts).await?;
    let dirs = PlaneDirs::new(&format!("hybrid-{identity}"))?;
    let proxy = free_port()?;
    let gateways = start_gateways(&GatewaySpec {
        label: identity.clone(),
        dirs: dirs.clone(),
        metastore_url: stack.base.clone(),
        account_id: Some(tenant.id.clone()),
        bootstrap_store: None,
        catalog_url: Some(format!(
            "http://127.0.0.1:{proxy}/api/2.1/unity-catalog/iceberg"
        )),
        query_port: free_port()?,
        ai_port: free_port()?,
    })?;
    let mut spec = AgentSpec::customer(&identity)?;
    spec.extra = dirs.agent_vars(&gateways.ai);
    spec.extra
        .push(("LAKE_AGENT_CATALOG_PROXY".into(), proxy.to_string()));
    let agent = AgentProcess::launch(&spec)?;
    Ok(Site {
        mode: SiteMode::Hybrid,
        workspace: ws,
        workspace_id: ws_id,
        gateway: gateways.query.clone(),
        ai_gateway: gateways.ai.clone(),
        dirs,
        control_dbs: vec![database::url(&Env::load())?],
        agent,
        agent_id: identity,
        tenant,
        _gateways: Some(gateways),
        owned_dir: true,
    })
}

async fn byoc(opts: SiteOptions) -> Result<Site> {
    let d: &Deployment = deployment()?;
    let tenant = d.account.on(&d.base);
    let (ws, ws_id) = workspace(&tenant, None, &opts).await?;
    let (query, ai) = d.gateways()?;
    let agent = d.agent()?;
    let env = Env::load();
    Ok(Site {
        mode: SiteMode::Byoc,
        workspace: ws,
        workspace_id: ws_id,
        gateway: query,
        ai_gateway: ai,
        dirs: d.dirs()?,
        control_dbs: vec![database::byoc_url(&env)?, database::url(&env)?],
        agent,
        agent_id: d.agent_id.clone(),
        tenant,
        _gateways: None,
        owned_dir: false,
    })
}
