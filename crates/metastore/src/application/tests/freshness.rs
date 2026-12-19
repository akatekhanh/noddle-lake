//! Which checks read past the caches after a tuple change
//! (lake_kernel::application::freshness): only the ones the change reaches,
//! and calls from a workspace just created after one refresh.

use chrono::Duration;

use super::fakes::{Harness, harness};
use super::{int, seed};
use lake_kernel::application::PageRequest;
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant};
use lake_kernel::ports::Consistency::{HigherConsistency as Fresh, MinimizeLatency as Cached};

/// (relation, object type, consistency) of the checks made since the last call.
fn seen(h: &Harness) -> Vec<(String, String, lake_kernel::ports::Consistency)> {
    let calls = h.authz.take();
    let levels = std::mem::take(&mut *h.authz.consistency.lock().unwrap());
    calls
        .into_iter()
        .zip(levels)
        .map(|(c, l)| (c.relation, c.object_type, l))
        .collect()
}

async fn list(h: &Harness, p: &Principal) -> usize {
    let (items, _) = h
        .services
        .catalogs
        .list_catalogs(p, PageRequest::default())
        .await
        .unwrap();
    items.len()
}

#[tokio::test]
async fn a_new_workspace_reads_fresh_only_where_its_tuples_reach() {
    let h = harness();
    seed(&h).await;
    *h.clock.0.lock().unwrap() += Duration::seconds(11);
    let admin = int("admin");
    // Quiet: every check reads the caches.
    seen(&h);
    assert!(list(&h, &admin).await > 0);
    assert!(seen(&h).iter().all(|(_, _, l)| *l == Cached));

    let ws = h
        .services
        .workspaces
        .create(&admin, "w9", None)
        .await
        .unwrap();
    seen(&h);
    h.authz.refreshed.lock().unwrap().clear();
    // From another workspace nothing the new tuples reach is asked.
    list(&h, &admin).await;
    assert!(seen(&h).iter().all(|(_, _, l)| *l == Cached));
    assert!(h.authz.refreshed.lock().unwrap().is_empty());

    // From the new one: its gate reads fresh, the catalogs read the caches
    // after one refresh of the caller's metastore#acting.
    let tenant = Tenant {
        workspace_id: ws.id,
        ..Tenant::dev()
    };
    let here = Principal::new("admin", tenant, false);
    assert!(list(&h, &here).await > 0);
    let checks = seen(&h);
    assert_eq!(
        checks[0],
        ("can_member".to_string(), "workspace".to_string(), Fresh)
    );
    assert!(
        checks[1..]
            .iter()
            .all(|(_, t, l)| t == "catalog" && *l == Cached)
    );
    let metastore = h.mem.lock().unwrap().metastore.clone().unwrap().id;
    assert_eq!(
        *h.authz.refreshed.lock().unwrap(),
        vec![RelationTuple::new(
            user("admin"),
            "acting",
            object(AuthzKind::Metastore, metastore)
        )]
    );

    // After the window everything reads the caches again.
    *h.clock.0.lock().unwrap() += Duration::seconds(11);
    list(&h, &here).await;
    assert!(seen(&h).iter().all(|(_, _, l)| *l == Cached));
}
