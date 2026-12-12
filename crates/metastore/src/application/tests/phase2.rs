//! Workspaces, bindings, groups, the EXTERNAL USE SCHEMA owner rule and
//! serving over the fakes.

use super::super::serving::CreateMart;
use super::fakes::{Harness, harness};
use super::{ext, int, seed, set_snapshot};
use crate::domain::{GroupChange, JobKind, Mart};
use lake_catalog::application::bindings::UpdateCatalog;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_kernel::application::AppError;
use lake_kernel::domain::{RelationTuple, Tenant, TupleOp};

fn outbox(h: &Harness) -> Vec<TupleOp> {
    std::mem::take(&mut h.mem.lock().unwrap().outbox)
}

fn writes(ops: &[TupleOp]) -> Vec<&RelationTuple> {
    ops.iter()
        .filter_map(|o| match o {
            TupleOp::Write(t) => Some(t),
            TupleOp::Delete(_) => None,
        })
        .collect()
}

fn external_use(principal: &str) -> Vec<RawChange> {
    vec![RawChange {
        principal: principal.into(),
        add: vec!["EXTERNAL USE SCHEMA".into()],
        remove: vec![],
    }]
}

const SCHEMA: SecurableRef<'static> = SecurableRef {
    securable_type: "schema",
    full_name: "c.s",
};

#[tokio::test]
async fn only_the_catalog_owner_grants_external_use_schema() {
    let h = harness();
    seed(&h).await;
    let p = &h.services.permissions;
    // eve passes every FGA check in the fake, yet does not own catalog c.
    let err = p
        .update(&ext("eve"), SCHEMA, external_use("bob"))
        .await
        .unwrap_err();
    match err {
        AppError::PermissionDenied(m) => assert_eq!(
            m,
            "PERMISSION_DENIED: only the catalog owner can grant EXTERNAL USE SCHEMA."
        ),
        other => panic!("{other:?}"),
    }
    p.update(&int("admin"), SCHEMA, external_use("bob"))
        .await
        .unwrap();
    // Ownership through a group counts: hand the catalog to group eng (bob is in it).
    let to_group = UpdateCatalog {
        owner: Some("eng".into()),
        ..Default::default()
    };
    h.services
        .bindings
        .update_catalog(&int("admin"), "c", to_group)
        .await
        .unwrap();
    p.update(&ext("bob"), SCHEMA, external_use("carol"))
        .await
        .unwrap();
    assert!(
        p.update(&int("admin"), SCHEMA, external_use("dave"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn isolating_a_catalog_binds_the_callers_workspace_read_write() {
    let h = harness();
    seed(&h).await;
    outbox(&h);
    let req = UpdateCatalog {
        isolation_mode: Some("ISOLATED".into()),
        ..Default::default()
    };
    let c = h
        .services
        .bindings
        .update_catalog(&int("admin"), "c", req)
        .await
        .unwrap();
    assert_eq!(c.isolation_mode.as_str(), "ISOLATED");
    let ops = outbox(&h);
    let relations: Vec<&str> = writes(&ops).iter().map(|t| t.relation.as_str()).collect();
    assert!(
        relations.contains(&"isolated") && relations.contains(&"bound_rw"),
        "{relations:?}"
    );
    let bindings = h
        .services
        .bindings
        .get(&int("admin"), "catalog", "c")
        .await
        .unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].workspace_id, Tenant::dev().workspace_id);
    let bad = UpdateCatalog {
        new_name: Some("c2".into()),
        ..Default::default()
    };
    assert!(
        h.services
            .bindings
            .update_catalog(&int("admin"), "c", bad)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_workspace_creator_becomes_its_admin() {
    let h = harness();
    let ids = seed(&h).await;
    let members = h
        .services
        .workspaces
        .members(&int("admin"), &ids.workspace)
        .await
        .unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].principal, "admin");
    assert_eq!(members[0].roles[0].name(), "WORKSPACE_ADMIN");
    assert!(
        h.services
            .workspaces
            .create(&int("admin"), "w2", None)
            .await
            .is_err(),
        "duplicate name"
    );
}

#[tokio::test]
async fn group_membership_changes_become_member_tuples() {
    let h = harness();
    let ids = seed(&h).await;
    outbox(&h);
    let changes = vec![
        GroupChange::AddMembers(vec!["carol".into()]),
        GroupChange::RemoveMembers(vec!["bob".into()]),
    ];
    let g = h
        .services
        .groups
        .patch(&int("admin"), &ids.group, changes)
        .await
        .unwrap();
    assert_eq!(g.members.iter().collect::<Vec<_>>(), vec!["carol"]);
    let ops = outbox(&h);
    let object = format!("group:{}", ids.group);
    assert!(
        ops.iter().any(
            |o| matches!(o, TupleOp::Delete(t) if t.object == object && t.relation == "member")
        )
    );
    assert!(
        ops.iter().any(
            |o| matches!(o, TupleOp::Write(t) if t.object == object && t.relation == "member")
        )
    );
}

#[tokio::test]
async fn a_mart_is_pinned_to_the_current_snapshot_and_queues_a_copy() {
    let h = harness();
    let ids = seed(&h).await;
    let (job_id, snapshot, ws) = {
        let mem = h.mem.lock().unwrap();
        let m = mem
            .marts
            .iter()
            .find(|m| m.id.to_string() == ids.mart)
            .unwrap();
        (m.last_job_id, m.snapshot_id, m.workspace_id)
    };
    assert_eq!(snapshot, 42);
    let job = h
        .mem
        .lock()
        .unwrap()
        .jobs
        .iter()
        .find(|j| j.id == job_id)
        .cloned()
        .unwrap();
    assert_eq!(job.kind, JobKind::ServeCopy);
    assert_eq!(job.payload["snapshot_id"], 42);
    assert_eq!(job.payload["target_table"], "m1");
    assert_eq!(job.payload["target_database"], Mart::target_database(ws));
    set_snapshot(&h, "t3", 43);
    let m = h
        .services
        .serving
        .refresh_mart(&int("admin"), &ids.mart)
        .await
        .unwrap();
    assert_eq!(m.snapshot_id, 43);
    assert_ne!(m.last_job_id, job_id);
    let empty = CreateMart {
        name: "m2".into(),
        source_table: "c.s.t".into(),
    };
    let err = h
        .services
        .serving
        .create_mart(&int("admin"), empty)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
}

#[tokio::test]
async fn data_tokens_live_at_most_fifteen_minutes() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.serving;
    let now = *h.clock.0.lock().unwrap();
    let t = s.create_data_token(&ext("eve"), None).await.unwrap();
    assert_eq!((t.expires_at - now).num_seconds(), 900);
    assert_eq!(t.gateway_url, "http://gateway.invalid");
    let short = s.create_data_token(&ext("eve"), Some(60)).await.unwrap();
    assert_eq!((short.expires_at - now).num_seconds(), 60);
    assert!(s.create_data_token(&ext("eve"), Some(901)).await.is_err());
}

#[tokio::test]
async fn a_denied_workspace_gate_stops_every_call() {
    let h = harness();
    seed(&h).await;
    h.authz.denied.lock().unwrap().push("can_member".into());
    let err = h
        .services
        .catalogs
        .list_catalogs(&ext("eve"), Default::default())
        .await
        .unwrap_err();
    match err {
        AppError::PermissionDenied(m) => {
            assert_eq!(
                m,
                "PERMISSION_DENIED: you are not a member of this workspace."
            );
        }
        other => panic!("{other:?}"),
    }
}
