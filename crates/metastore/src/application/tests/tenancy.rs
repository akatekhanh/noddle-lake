//! Phase 5 tenancy over the fakes: the account console's operations (also
//! the recording test's drivers), quotas, suspension, products, engines,
//! data-plane admission and the platform plane.

use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::application::accounts::{AccountChange, NewAccount, QuotaChange};
use crate::application::tenancy::data_planes::AgentChange;
use crate::application::tenancy::require_product;
use crate::domain::data_plane::managed_plane_id;
use crate::domain::{
    AccountStatus, DataPlane, DeploymentMode, Engine, MetastoreChange, PlaneAgent, PlaneKind,
    Product, Refusal,
};
use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

fn set_mode(h: &Harness, mode: DeploymentMode) {
    let mut reg = h.tenancy.reg.lock().unwrap();
    for (a, _) in reg.accounts.iter_mut() {
        if a.id == Tenant::dev().account_id {
            a.mode = mode;
        }
    }
}

fn edit_dev(h: &Harness, f: impl FnOnce(&mut crate::domain::Account)) {
    let mut reg = h.tenancy.reg.lock().unwrap();
    if let Some((a, _)) = reg
        .accounts
        .iter_mut()
        .find(|(a, _)| a.id == Tenant::dev().account_id)
    {
        f(a);
    }
}

/// A customer plane of the dev account, inserted directly.
fn customer_plane(h: &Harness, name: &str, identity: &str) -> Uuid {
    let id = Uuid::new_v4();
    h.tenancy.reg.lock().unwrap().planes.push(DataPlane {
        id,
        account_id: Some(Tenant::dev().account_id),
        name: name.into(),
        kind: PlaneKind::Customer,
        urls: crate::domain::data_plane::PlaneUrls::default(),
        agents: vec![PlaneAgent {
            identity: identity.into(),
            added_at: chrono::Utc::now(),
            revoked_at: None,
        }],
    });
    id
}

fn metastore_id(h: &Harness) -> String {
    h.mem
        .lock()
        .unwrap()
        .metastore
        .as_ref()
        .map(|m| m.id.to_string())
        .unwrap_or_default()
}

/// Drivers of the account console's tenancy operations.
pub(super) async fn drive_tenancy(
    h: &Harness,
    op: &str,
    p: &Principal,
) -> Option<Result<(), AppError>> {
    let s = &h.services;
    Some(match op {
        "listMetastores" => s.metastores.list(p).await.map(drop),
        "getMetastore" => s.metastores.get(p, &metastore_id(h)).await.map(drop),
        "updateMetastore" => {
            let change = MetastoreChange {
                owner: None,
                external_access_enabled: Some(true),
            };
            let id = metastore_id(h);
            s.metastores.update(p, &id, &change).await.map(drop)
        }
        "getAccountSummary" => s.tenancy.summary(p).await.map(drop),
        "listDataPlaneRegistrations" => s.data_planes.registrations(p).await.map(drop),
        "registerDataPlane" => {
            set_mode(h, DeploymentMode::Hybrid);
            let r = s.data_planes.register(p, "rec-plane", "rec-agent").await;
            set_mode(h, DeploymentMode::Saas);
            r.map(drop)
        }
        "updateDataPlaneAgents" => {
            let id = customer_plane(h, "rec-plane-2", "rec-agent-2");
            let change = AgentChange {
                add: vec!["rec-agent-3".into()],
                revoke: vec![],
            };
            s.data_planes
                .update_agents(p, &id.to_string(), &change)
                .await
                .map(drop)
        }
        // Phase 11: the account console's platform operations.
        _ => return super::platform_ops::drive_platform_ops(h, op, p).await,
    })
}

fn new_account(name: &str, mode: &str) -> NewAccount {
    NewAccount {
        name: name.into(),
        display_name: None,
        region: None,
        deployment_mode: Some(mode.into()),
        first_admin: "ada".into(),
        quotas: None,
        products: None,
        engines: None,
    }
}

// covers("AC-TEN-02")
#[tokio::test]
async fn a_platform_admin_creates_an_account_with_its_own_store() {
    // No seed: the fakes keep one metastore and unscoped workspace names,
    // so the new account is provisioned into an empty store.
    let h = harness();
    let made = h
        .services
        .platform
        .create("root", &new_account("acme", "saas"))
        .await
        .unwrap();
    let a = made.view.account;
    assert_eq!(a.status, AccountStatus::Active);
    assert_eq!(a.products, Product::ALL.to_vec(), "contract default: both");
    assert!(a.fga_store.is_some_and(|s| s.starts_with("store-acme")));
    assert!(made.deployment_token.is_none(), "saas gets no token");
    let again = h
        .services
        .platform
        .create("root", &new_account("acme", "saas"))
        .await;
    assert!(matches!(again, Err(AppError::AlreadyExists(_))));
    let stranger = h
        .services
        .platform
        .create("mallory", &new_account("other", "saas"))
        .await;
    assert!(matches!(stranger, Err(AppError::PermissionDenied(_))));
}

// covers("AC-TEN-06")
#[tokio::test]
async fn a_byoc_account_gets_a_token_shown_once_and_checked_in_constant_time() {
    let h = harness();
    seed(&h).await;
    let made = h
        .services
        .platform
        .create("root", &new_account("byoc-co", "byoc"))
        .await
        .unwrap();
    let token = made.deployment_token.expect("byoc token");
    let id = made.view.account.id.to_string();
    assert!(
        h.services
            .platform
            .deployment_record(&id, &token)
            .await
            .is_ok()
    );
    let wrong = h.services.platform.deployment_record(&id, "nope").await;
    assert!(matches!(wrong, Err(AppError::Unauthenticated(_))));
}

// covers("AC-TEN-03")
#[tokio::test]
async fn a_suspended_account_is_refused_and_can_be_reactivated() {
    let h = harness();
    seed(&h).await;
    let dev = Tenant::dev().account_id.to_string();
    let suspend = AccountChange {
        status: Some("suspended".into()),
        ..AccountChange::default()
    };
    let a = h
        .services
        .platform
        .update("root", &dev, &suspend)
        .await
        .unwrap();
    assert_eq!(a.account.status, AccountStatus::Suspended);
    let account = h.services.tenancy.resolve(None).await.unwrap();
    assert!(matches!(
        crate::application::tenancy::require_active(&account),
        Err(AppError::PermissionDenied(_))
    ));
    let resume = AccountChange {
        status: Some("active".into()),
        ..AccountChange::default()
    };
    h.services
        .platform
        .update("root", &dev, &resume)
        .await
        .unwrap();
    let account = h.services.tenancy.resolve(None).await.unwrap();
    assert!(crate::application::tenancy::require_active(&account).is_ok());
}

// covers("AC-TEN-04")
#[tokio::test]
async fn workspaces_past_a_quota_are_resource_exhausted() {
    let h = harness();
    seed(&h).await;
    let existing = h.mem.lock().unwrap().workspaces.len() as i64;
    let dev = Tenant::dev().account_id.to_string();
    let tight = AccountChange {
        quotas: Some(QuotaChange {
            max_workspaces: Some(existing),
            workspace_creations_per_day: None,
            max_running_workers: None,
        }),
        ..AccountChange::default()
    };
    h.services
        .platform
        .update("root", &dev, &tight)
        .await
        .unwrap();
    let admin = int("admin");
    let refused = h.services.workspaces.create(&admin, "w-over", None).await;
    assert!(matches!(refused, Err(AppError::ResourceExhausted(_))));
    assert_eq!(h.mem.lock().unwrap().workspaces.len() as i64, existing);
    let raised = AccountChange {
        quotas: Some(QuotaChange {
            max_workspaces: Some(existing + 1),
            workspace_creations_per_day: None,
            max_running_workers: None,
        }),
        ..AccountChange::default()
    };
    h.services
        .platform
        .update("root", &dev, &raised)
        .await
        .unwrap();
    let ws = h.services.workspaces.create(&admin, "w-over", None).await;
    assert_eq!(ws.unwrap().data_plane_id, Some(managed_plane_id()));
}

// covers("AC-PROD-01")
#[tokio::test]
async fn a_disabled_product_is_permission_denied() {
    let h = harness();
    seed(&h).await;
    edit_dev(&h, |a| a.products = vec![Product::Lakehouse]);
    let p = ext("eve");
    let ai = h.services.tenancy.ensure_product(&p, Product::Ai).await;
    assert!(matches!(ai, Err(AppError::PermissionDenied(_))));
    assert!(
        h.services
            .tenancy
            .ensure_product(&p, Product::Lakehouse)
            .await
            .is_ok()
    );
    let account = h.services.tenancy.resolve(None).await.unwrap();
    assert!(require_product(&account, Product::Lakehouse).is_ok());
}

#[tokio::test]
async fn add_on_engines_are_gated_per_account() {
    let h = harness();
    let dev = Tenant::dev().account_id;
    let engines = h.services.tenancy.enabled_engines(dev).await.unwrap();
    assert_eq!(engines, vec![Engine::Duckdb]);
    let spark = h.services.tenancy.ensure_engine(dev, Engine::Spark).await;
    assert!(matches!(spark, Err(AppError::PermissionDenied(_))));
    edit_dev(&h, |a| a.engines = vec![Engine::Spark]);
    assert!(
        h.services
            .tenancy
            .ensure_engine(dev, Engine::Spark)
            .await
            .is_ok()
    );
}

// covers("AC-TEN-05")
#[tokio::test]
async fn agents_are_admitted_only_when_registered_and_not_revoked() {
    let h = harness();
    seed(&h).await;
    let planes = &h.services.data_planes;
    let ok = planes.admit("agent-a", false).await.unwrap().unwrap();
    assert_eq!(ok.data_plane_id, managed_plane_id());
    assert_eq!(
        planes.admit("agent-a", true).await.unwrap(),
        Err(Refusal::Duplicate)
    );
    assert_eq!(
        planes.admit("ghost", false).await.unwrap(),
        Err(Refusal::NotRegistered)
    );
    set_mode(&h, DeploymentMode::Hybrid);
    let admin = int("admin");
    let plane = planes.register(&admin, "east", "east-1").await.unwrap();
    assert!(planes.admit("east-1", false).await.unwrap().is_ok());
    let dup = planes.register(&admin, "west", "agent-a").await;
    assert!(matches!(dup, Err(AppError::AlreadyExists(_))));
    let revoke = AgentChange {
        add: vec![],
        revoke: vec!["east-1".into()],
    };
    planes
        .update_agents(&admin, &plane.id.to_string(), &revoke)
        .await
        .unwrap();
    assert_eq!(
        planes.admit("east-1", false).await.unwrap(),
        Err(Refusal::NotRegistered)
    );
}

#[tokio::test]
async fn placement_follows_the_account_mode() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let named = h
        .services
        .workspaces
        .create(&admin, "w-named", Some(&managed_plane_id().to_string()))
        .await;
    assert!(
        named.is_err(),
        "a managed-plane account names no data plane"
    );
    let saas = h.services.data_planes.register(&admin, "p", "x-1").await;
    assert!(matches!(saas, Err(AppError::InvalidParameter(_))));
}
