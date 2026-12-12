//! The account_admin role on users, service principals and groups
//! (AC-ID-03).

use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::application::identity::{AdminTarget, UserChange};
use crate::domain::account_admin::AccountAdmin;
use lake_kernel::application::AppError;
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};
use lake_kernel::ports::Consistency;

fn admin_tuple(subject: String) -> RelationTuple {
    let account = object(AuthzKind::Account, Tenant::dev().account_id);
    RelationTuple::new(subject, "admin", account)
}

fn take_outbox(h: &Harness) -> Vec<TupleOp> {
    std::mem::take(&mut h.mem.lock().unwrap().outbox)
}

async fn new_user(h: &Harness, name: &str) -> String {
    let req = UserChange {
        user_name: Some(name.into()),
        ..Default::default()
    };
    let u = h.services.identity.create_user(&int("admin"), req).await;
    u.unwrap().id.to_string()
}

// covers("AC-ID-03")
#[tokio::test]
async fn an_account_admin_gives_and_removes_the_role_and_the_last_one_stays() {
    let h = harness();
    let ids = seed(&h).await;
    let (admin, id) = (int("admin"), &h.services.identity);
    let alice = new_user(&h, "alice@example.com").await;
    take_outbox(&h);
    // Given: the tuple is written with the row, and checks after it skip caches.
    id.set_account_admin(&admin, AdminTarget::User(&alice), true)
        .await
        .unwrap();
    let alice_tuple = admin_tuple(user("alice@example.com"));
    assert_eq!(take_outbox(&h), vec![TupleOp::Write(alice_tuple.clone())]);
    h.authz.consistency.lock().unwrap().clear();
    let set = id.admin_set(&admin).await.unwrap();
    assert!(set.holds(&AccountAdmin::user("alice@example.com")));
    assert!(
        set.holds(&AccountAdmin::user("admin")),
        "seeded from configuration"
    );
    let seen = h.authz.consistency.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&Consistency::HigherConsistency));
    // A non-admin is refused.
    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_account_admin".into());
    let refused = id
        .set_account_admin(&ext("eve"), AdminTarget::User(&alice), false)
        .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    h.authz.denied.lock().unwrap().clear();
    // Service principals and groups hold it too.
    let sp = id.create_sp(&admin, "robot", None).await.unwrap();
    let sp_target = sp.id.to_string();
    id.set_account_admin(&admin, AdminTarget::ServicePrincipal(&sp_target), true)
        .await
        .unwrap();
    id.set_account_admin(&admin, AdminTarget::Group(&ids.group), true)
        .await
        .unwrap();
    let group = Uuid::parse_str(&ids.group).unwrap();
    let set = id.admin_set(&admin).await.unwrap();
    assert!(set.holds(&AccountAdmin::service_principal(sp.application_id)));
    assert!(set.holds(&AccountAdmin::group(group)));
    take_outbox(&h);
    // Removing one of several holders deletes its tuple.
    id.set_account_admin(&admin, AdminTarget::User(&alice), false)
        .await
        .unwrap();
    assert_eq!(take_outbox(&h), vec![TupleOp::Delete(alice_tuple)]);
    the_last_holder_cannot_go(&h, &admin, &sp_target, group).await;
}

/// Remove holders until the group is the last: removing it, by a roles
/// change or by deleting the group, is FAILED_PRECONDITION.
async fn the_last_holder_cannot_go(h: &Harness, admin: &Principal, sp: &str, group: Uuid) {
    let id = &h.services.identity;
    let seeded = new_user(h, "admin").await;
    id.set_account_admin(admin, AdminTarget::User(&seeded), false)
        .await
        .unwrap();
    id.delete_sp(admin, sp).await.unwrap();
    take_outbox(h);
    let g = group.to_string();
    let last = id
        .set_account_admin(admin, AdminTarget::Group(&g), false)
        .await;
    assert!(
        matches!(last, Err(AppError::FailedPrecondition(_))),
        "{last:?}"
    );
    let deleted = h.services.groups.delete(admin, &g).await;
    assert!(
        matches!(deleted, Err(AppError::FailedPrecondition(_))),
        "{deleted:?}"
    );
    assert!(take_outbox(h).is_empty(), "nothing changed");
    let set = id.admin_set(admin).await.unwrap();
    assert!(set.holds(&AccountAdmin::group(group)));
}
