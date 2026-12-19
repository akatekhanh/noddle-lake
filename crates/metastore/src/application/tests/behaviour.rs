//! Behaviour of the phase-1 services over the fakes.

use chrono::Duration;

use super::fakes::harness;
use super::{change, create_table, ext, int, ns, path, seed};
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_kernel::application::{AppError, Missing};
use lake_kernel::domain::{RelationTuple, TupleOp};
use lake_kernel::ports::Consistency;

fn table_ref() -> SecurableRef<'static> {
    SecurableRef {
        securable_type: "table",
        full_name: "c.s.t",
    }
}

#[tokio::test]
async fn internal_callers_skip_external_only_checks() {
    let h = harness();
    seed(&h).await;
    h.authz.take();
    h.services
        .iceberg
        .load_table(&int("job"), &path("t"), true)
        .await
        .unwrap();
    assert!(
        h.authz
            .take()
            .iter()
            .all(|c| c.relation != "can_external_use_schema")
    );
}

#[tokio::test]
async fn denied_check_is_permission_denied_with_the_copy_text() {
    let h = harness();
    seed(&h).await;
    // A browsable table (getTable answers) whose action needs MANAGE.
    h.authz.denied.lock().unwrap().push("can_manage".into());
    h.services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap();
    let err = h
        .services
        .policies
        .get(&ext("eve"), "c.s.t")
        .await
        .unwrap_err();
    match err {
        AppError::PermissionDenied(m) => assert_eq!(
            m,
            "PERMISSION_DENIED: you do not have MANAGE on this table."
        ),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unbrowsable_catalog_is_not_found() {
    let h = harness();
    seed(&h).await;
    h.authz.denied.lock().unwrap().push("can_browse".into());
    let err = h
        .services
        .catalogs
        .get_catalog(&ext("eve"), "c")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::NotFound(Missing::Catalog, _)));
}

#[tokio::test]
async fn grants_are_validated_and_become_outbox_tuples() {
    let h = harness();
    seed(&h).await;
    let bad = vec![RawChange {
        principal: "bob".into(),
        add: vec!["USE CATALOG".into()],
        remove: vec![],
    }];
    let err = h
        .services
        .permissions
        .update(&int("admin"), table_ref(), bad)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    h.mem.lock().unwrap().outbox.clear();
    let ok = vec![RawChange {
        principal: "bob".into(),
        add: vec!["select".into()],
        remove: vec![],
    }];
    let list = h
        .services
        .permissions
        .update(&int("admin"), table_ref(), ok)
        .await
        .unwrap();
    assert_eq!(list[0].privileges, vec!["SELECT"]);
    let outbox = h.mem.lock().unwrap().outbox.clone();
    assert!(
        matches!(&outbox[..], [TupleOp::Write(RelationTuple { relation, .. })] if relation == "g_select")
    );
}

#[tokio::test]
async fn checks_prefer_fresh_reads_right_after_a_change() {
    let h = harness();
    seed(&h).await;
    h.authz.consistency.lock().unwrap().clear();
    h.services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap();
    *h.clock.0.lock().unwrap() += Duration::seconds(11);
    h.services
        .catalogs
        .get_table(&ext("eve"), "c.s.t")
        .await
        .unwrap();
    let seen = h.authz.consistency.lock().unwrap().clone();
    // Each call checks the workspace gate, then SELECT.
    use Consistency::{HigherConsistency as Fresh, MinimizeLatency as Fast};
    assert_eq!(seen, vec![Fresh, Fresh, Fast, Fast]);
}

#[tokio::test]
async fn a_failed_requirement_is_a_commit_conflict() {
    let h = harness();
    seed(&h).await;
    let mut c = change("t");
    c.requirements = vec![iceberg::TableRequirement::UuidMatch {
        uuid: uuid::Uuid::from_u128(999),
    }];
    let err = h
        .services
        .iceberg
        .commit_table(&int("admin"), "c", c)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::CommitConflict(_)), "{err:?}");
}

#[tokio::test]
async fn staged_create_becomes_visible_on_first_commit() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let mut req = create_table("st");
    req.stage_create = true;
    let staged = h
        .services
        .iceberg
        .create_table(&admin, &ns(), req, false)
        .await
        .unwrap();
    assert!(staged.metadata_location.is_none());
    assert!(
        h.services
            .catalogs
            .get_table(&admin, "c.s.st")
            .await
            .is_err(),
        "staged tables are invisible"
    );
    let mut c = change("st");
    c.requirements = vec![iceberg::TableRequirement::NotExist];
    let done = h
        .services
        .iceberg
        .commit_table(&admin, "c", c)
        .await
        .unwrap();
    assert!(done.metadata_location.contains("/metadata/00000-"));
    h.services
        .catalogs
        .get_table(&admin, "c.s.st")
        .await
        .unwrap();
}

#[tokio::test]
async fn cancelling_twice_is_rejected_by_the_state_machine() {
    let h = harness();
    let job = seed(&h).await.job;
    h.services.jobs.cancel(&int("admin"), &job).await.unwrap();
    let err = h
        .services
        .jobs
        .cancel(&int("admin"), &job)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)));
}
