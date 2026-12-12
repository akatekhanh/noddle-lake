//! Security review 2026-12-11, findings 4, 5 and 9, over the fakes: one
//! strict principal-name rule before anything commits; revokes and owner
//! transfers delete the stored subject's tuple; owners are compared by
//! subject; the permissions endpoints hide securables the caller cannot see.

use std::collections::BTreeSet;

use chrono::Utc;
use uuid::Uuid;

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::domain::{Group, GroupChange};
use lake_catalog::application::bindings::UpdateCatalog;
use lake_catalog::application::permissions::{RawChange, SecurableRef};
use lake_kernel::application::AppError;
use lake_kernel::domain::tuple::{group_members, object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple, TupleOp};

const TABLE: SecurableRef<'static> = SecurableRef {
    securable_type: "table",
    full_name: "c.s.t",
};

const SCHEMA: SecurableRef<'static> = SecurableRef {
    securable_type: "schema",
    full_name: "c.s",
};

fn change(principal: &str, add: &[&str], remove: &[&str]) -> Vec<RawChange> {
    let owned = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    vec![RawChange {
        principal: principal.into(),
        add: owned(add),
        remove: owned(remove),
    }]
}

fn outbox_len(h: &Harness) -> usize {
    h.mem.lock().unwrap().outbox.len()
}

fn outbox_has(h: &Harness, op: &TupleOp) -> bool {
    h.mem.lock().unwrap().outbox.contains(op)
}

fn table_id(h: &Harness) -> Uuid {
    let mem = h.mem.lock().unwrap();
    mem.tables.iter().find(|t| t.name == "t").unwrap().id
}

/// A group written straight into the directory, as SCIM sync could leave it.
fn plant_group(h: &Harness, name: &str, members: &[&str]) -> Uuid {
    let id = Uuid::new_v4();
    let members: BTreeSet<String> = members.iter().map(|m| m.to_string()).collect();
    h.mem.lock().unwrap().groups.push(Group {
        id,
        display_name: name.into(),
        members,
        created_at: Utc::now(),
    });
    id
}

#[tokio::test]
async fn names_that_cannot_be_tuple_ids_are_refused_before_anything_commits() {
    let h = harness();
    let ids = seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    let before = outbox_len(&h);
    for bad in ["a b", "*", "user:x", "eng#member"] {
        let r = s
            .permissions
            .update(&admin, TABLE, change(bad, &["SELECT"], &[]))
            .await;
        assert!(
            matches!(r, Err(AppError::InvalidParameter(_))),
            "{bad}: {r:?}"
        );
        let r = s
            .jobs
            .update_permissions(&admin, &ids.job, change(bad, &["CAN_VIEW"], &[]))
            .await;
        assert!(r.is_err(), "{bad}");
        let r = s
            .oltp
            .update_permissions(&admin, "db1", change(bad, &["CAN_USE"], &[]))
            .await;
        assert!(r.is_err(), "{bad}");
        let r = s
            .workspaces
            .update_members(&admin, &ids.workspace, change(bad, &["MEMBER"], &[]))
            .await;
        assert!(r.is_err(), "{bad}");
        let r = s
            .groups
            .patch(
                &admin,
                &ids.group,
                vec![GroupChange::AddMembers(vec![bad.into()])],
            )
            .await;
        assert!(r.is_err(), "{bad}");
        let owner = UpdateCatalog {
            owner: Some(bad.into()),
            ..Default::default()
        };
        assert!(
            s.bindings.update_catalog(&admin, "c", owner).await.is_err(),
            "{bad}"
        );
    }
    assert_eq!(outbox_len(&h), before, "nothing was committed");
    // Users are emails under SCIM: '@' and '.' are fine.
    s.permissions
        .update(&admin, TABLE, change("ann@example.com", &["SELECT"], &[]))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_revoke_deletes_the_users_tuple_after_a_same_name_group_appears() {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    let p = &h.services.permissions;
    p.update(&admin, TABLE, change("analysts", &["SELECT"], &[]))
        .await
        .unwrap();
    let as_user = RelationTuple::new(
        user("analysts"),
        "g_select",
        object(AuthzKind::Table, table_id(&h)),
    );
    assert!(outbox_has(&h, &TupleOp::Write(as_user.clone())));
    let group = plant_group(&h, "analysts", &[]);
    p.update(&admin, TABLE, change("analysts", &[], &["SELECT"]))
        .await
        .unwrap();
    assert!(outbox_has(&h, &TupleOp::Delete(as_user)));
    let as_group = RelationTuple::new(
        group_members(group),
        "g_select",
        object(AuthzKind::Table, table_id(&h)),
    );
    assert!(!outbox_has(&h, &TupleOp::Delete(as_group)));
}

#[tokio::test]
async fn a_group_cannot_take_the_name_of_a_user_holding_grants() {
    let h = harness();
    seed(&h).await;
    let (admin, s) = (int("admin"), &h.services);
    s.permissions
        .update(&admin, TABLE, change("carol", &["SELECT"], &[]))
        .await
        .unwrap();
    let r = s.groups.create(&admin, "carol", vec![]).await;
    assert!(matches!(r, Err(AppError::InvalidParameter(_))), "{r:?}");
    // The job owner "admin" holds ownership as a user too; so does a rename.
    let tmp = s.groups.list(&admin, Some("tmp")).await.unwrap().remove(0);
    let rename = vec![GroupChange::Rename("admin".into())];
    assert!(
        s.groups
            .patch(&admin, &tmp.id.to_string(), rename)
            .await
            .is_err()
    );
    assert!(s.groups.create(&admin, "fresh", vec![]).await.is_ok());
}

#[tokio::test]
async fn an_ownership_transfer_deletes_the_old_owners_stored_tuple() {
    let h = harness();
    seed(&h).await;
    let (admin, b) = (int("admin"), &h.services.bindings);
    let to = |owner: &str| UpdateCatalog {
        owner: Some(owner.into()),
        ..Default::default()
    };
    b.update_catalog(&admin, "c", to("olduser")).await.unwrap();
    let catalog = h.mem.lock().unwrap().catalogs[0].clone();
    assert_eq!(catalog.owner_subject, Some(user("olduser")));
    plant_group(&h, "olduser", &[]);
    b.update_catalog(&admin, "c", to("eng")).await.unwrap();
    let old = RelationTuple::new(
        user("olduser"),
        "owner",
        object(AuthzKind::Catalog, catalog.id),
    );
    assert!(outbox_has(&h, &TupleOp::Delete(old)));
    let eng = h.mem.lock().unwrap().catalogs[0]
        .owner_subject
        .clone()
        .unwrap();
    assert!(
        eng.starts_with("group:") && eng.ends_with("#member"),
        "{eng}"
    );
}

#[tokio::test]
async fn a_user_named_like_the_owning_group_is_not_the_owner() {
    let h = harness();
    seed(&h).await;
    let to_group = UpdateCatalog {
        owner: Some("eng".into()),
        ..Default::default()
    };
    h.services
        .bindings
        .update_catalog(&int("admin"), "c", to_group)
        .await
        .unwrap();
    let p = &h.services.permissions;
    let grant = change("dave", &["EXTERNAL USE SCHEMA"], &[]);
    let r = p.update(&ext("eng"), SCHEMA, grant.clone()).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
    p.update(&ext("bob"), SCHEMA, grant).await.unwrap();
}

#[tokio::test]
async fn permissions_of_a_securable_the_caller_cannot_see_are_not_found() {
    let h = harness();
    seed(&h).await;
    let p = &h.services.permissions;
    h.authz
        .denied
        .lock()
        .unwrap()
        .extend(["can_read_metadata".to_string(), "can_manage".to_string()]);
    let zed = ext("zed");
    let r = p.get(&zed, TABLE, None).await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
    let r = p.effective(&zed, TABLE, None).await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
    let r = p.effective(&zed, TABLE, Some("bob")).await;
    assert!(
        matches!(r, Err(AppError::NotFound(..))),
        "asking about another: {r:?}"
    );
    // A direct grant makes it visible; asking about someone else still needs MANAGE.
    let denied = std::mem::take(&mut *h.authz.denied.lock().unwrap());
    p.update(&int("admin"), TABLE, change("zed", &["MODIFY"], &[]))
        .await
        .unwrap();
    *h.authz.denied.lock().unwrap() = denied;
    assert_eq!(p.get(&zed, TABLE, None).await.unwrap().len(), 1);
    assert!(p.effective(&zed, TABLE, None).await.is_ok());
    let r = p.effective(&zed, TABLE, Some("bob")).await;
    assert!(matches!(r, Err(AppError::PermissionDenied(_))), "{r:?}");
}

#[tokio::test]
async fn the_get_privilege_alone_makes_a_securable_visible() {
    let h = harness();
    seed(&h).await;
    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_manage".to_string());
    let zed = ext("zed");
    let p = &h.services.permissions;
    assert!(p.get(&zed, TABLE, None).await.unwrap().is_empty());
    assert!(p.effective(&zed, TABLE, None).await.is_ok());
}
