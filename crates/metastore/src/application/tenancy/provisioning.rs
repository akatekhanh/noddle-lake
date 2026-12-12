//! Provisioning a tenant (tenancy.rules): the account row with its own
//! authorization store, the metastore and its admin, the default workspace
//! on its data plane, and the system catalog. Every step is idempotent, so
//! the bootstrap account is provisioned at each start and a byoc deployment
//! at each pull until it is complete.

use std::sync::Arc;

use super::super::Core;
use super::super::bootstrap::{Admins, BootstrapService};
use super::super::oltp::OltpService;
use super::super::system::SystemService;
use crate::domain::data_plane::managed_plane_id;
use crate::domain::tenancy::{Product, Quotas, bootstrap_workspace_id};
use crate::domain::{
    Account, AccountStatus, DataPlane, DeploymentMode, MetastoreRecord, PlaneAgent, PlaneKind,
};
use lake_catalog::domain::Metastore;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Tenant;
use lake_kernel::domain::tuple::user;

/// Who seeds what at startup (configuration).
#[derive(Clone, Debug, Default)]
pub struct BootstrapAccount {
    /// LAKE_ACCOUNT_NAME (a byoc deployment: its account's name).
    pub name: String,
    pub admins: Admins,
    /// The OpenFGA store the account keeps its tuples in when its row has
    /// none yet (the `noddle-lake` store of earlier phases); None creates one.
    pub store: Option<String>,
    /// LAKE_MANAGED_AGENTS: identities of the managed data plane.
    pub managed_agents: Vec<String>,
}

/// The tenant whose default workspace provisioning creates.
pub fn tenant_of(account: &Account) -> Tenant {
    Tenant {
        account_id: account.id,
        workspace_id: account
            .default_workspace_id
            .unwrap_or_else(|| bootstrap_workspace_id(account.id)),
    }
}

/// Everything of `account` beyond its row, which must exist with its
/// authorization store. Returns the account with its default workspace set.
pub(crate) async fn provision(
    core: &Arc<Core>,
    account: &Account,
    admins: &Admins,
    by: &str,
) -> AppResult<Account> {
    let tenant = tenant_of(account);
    let ms = BootstrapService::new(core.clone())
        .ensure_metastore(tenant, &account.name, admins)
        .await?;
    describe_metastore(core, account, &ms, admins, by).await?;
    SystemService::new(core.clone())
        .ensure_catalog(tenant)
        .await?;
    // ADR-032 part 3: instances made before their catalogs existed.
    OltpService::new(core.clone())
        .ensure_catalogs(tenant)
        .await?;
    if account.mode.uses_managed_plane() || is_bootstrap(core, account) {
        core.deps
            .tenancy
            .planes
            .assign_unplaced(account.id, managed_plane_id())
            .await?;
    }
    let mut done = account.clone();
    if done.default_workspace_id != Some(tenant.workspace_id) {
        done.default_workspace_id = Some(tenant.workspace_id);
        core.deps.tenancy.accounts.update(&done).await?;
    }
    Ok(done)
}

/// Whether `account` is this process's bootstrap account: its workspaces
/// run on the managed plane (LAKE_MANAGED_AGENTS) in every process mode,
/// so a database that served saas and hybrid processes keeps working.
pub(crate) fn is_bootstrap(core: &Core, account: &Account) -> bool {
    account.id == core.deps.settings.tenancy.bootstrap.account_id
}

/// Owner, region and storage root of a metastore that has none yet (the
/// first metastore admin becomes its owner).
async fn describe_metastore(
    core: &Core,
    account: &Account,
    ms: &Metastore,
    admins: &Admins,
    by: &str,
) -> AppResult<()> {
    let tenant = tenant_of(account);
    let mut uow = core.begin(tenant).await?;
    let Some(mut record) = uow.metastores().get(ms.id).await? else {
        return Err(AppError::internal("the metastore row vanished"));
    };
    if record.owner.is_some() {
        return Ok(());
    }
    record = MetastoreRecord {
        owner: admins.metastore.first().cloned(),
        owner_subject: admins.metastore.first().map(|a| user(a)),
        region: record.region.or_else(|| account.region.clone()),
        // ADR-038 default: a new metastore's managed storage is its
        // account's prefix; one described before keeps its root.
        storage_root: Some(core.layout.account_root(account.id)),
        created_by: Some(by.to_string()),
        ..record
    };
    uow.metastores().save(&record).await?;
    core.commit(uow, tenant).await
}

/// Startup: the bootstrap account exists in its current shape, the managed
/// plane holds the configured agents, and the account is provisioned.
pub(crate) async fn ensure_bootstrap(
    core: &Arc<Core>,
    seed: &BootstrapAccount,
) -> AppResult<Account> {
    let settings = &core.deps.settings;
    let template = Account {
        id: settings.tenancy.bootstrap.account_id,
        name: seed.name.clone(),
        display_name: None,
        status: AccountStatus::Active,
        suspended_at: None,
        mode: settings.deployment_mode,
        region: None,
        first_admin: seed.admins.account.first().cloned(),
        quotas: Quotas::BOOTSTRAP,
        products: Product::ALL.to_vec(),
        engines: vec![],
        fga_store: seed.store.clone(),
        default_workspace_id: Some(settings.tenancy.bootstrap.workspace_id),
        created_at: core.now(),
        deployment: None,
    };
    let mut account = core.deps.tenancy.accounts.ensure(&template).await?;
    let mut changed = false;
    if account.fga_store.is_none() {
        account.fga_store = Some(match &seed.store {
            Some(s) => s.clone(),
            None => core.deps.tenancy.stores.create_store(&account.name).await?,
        });
        changed = true;
    }
    // A database may serve a saas process today and a hybrid one tomorrow
    // (dev, e2e): the bootstrap account follows the process. A byoc
    // deployment's account stays byoc.
    if account.mode != template.mode && settings.deployment_mode != DeploymentMode::Byoc {
        account.mode = template.mode;
        changed = true;
    }
    if changed {
        core.deps.tenancy.accounts.update(&account).await?;
    }
    seed_managed_plane(core, &seed.managed_agents).await?;
    provision(core, &account, &seed.admins, "system").await
}

/// The managed plane exists and holds the configured agent identities.
pub(crate) async fn seed_managed_plane(core: &Core, agents: &[String]) -> AppResult<()> {
    let plane = DataPlane {
        id: managed_plane_id(),
        account_id: None,
        name: "managed".into(),
        kind: PlaneKind::Managed,
        urls: crate::domain::data_plane::PlaneUrls::default(),
        agents: agents
            .iter()
            .map(|identity| PlaneAgent {
                identity: identity.clone(),
                added_at: core.now(),
                revoked_at: None,
            })
            .collect(),
    };
    let skipped = core.deps.tenancy.planes.seed(&plane, "system").await?;
    for identity in skipped {
        tracing::warn!(%identity, "LAKE_MANAGED_AGENTS names an agent registered to a customer data plane; skipped");
    }
    Ok(())
}
