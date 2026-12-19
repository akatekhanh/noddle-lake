use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::*;
use crate::domain::tuple::{object, user};

struct Now(Mutex<DateTime<Utc>>);

impl Clock for Now {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn ws(n: u128) -> String {
    object(AuthzKind::Workspace, id(n))
}

fn check(who: &str, relation: &str, kind: AuthzKind, n: u128) -> RelationTuple {
    RelationTuple::new(user(who), relation, object(kind, id(n)))
}

const METASTORE: u128 = 900;

/// What createWorkspace writes for workspace `n`, created by `who`.
fn create_workspace(n: u128, who: &str) -> Vec<TupleOp> {
    let w = ws(n);
    vec![
        TupleOp::Write(RelationTuple::new(
            w.clone(),
            "workspace",
            object(AuthzKind::Tokens, id(n)),
        )),
        TupleOp::Write(RelationTuple::new(
            object(AuthzKind::Account, id(1)),
            "account",
            w.clone(),
        )),
        TupleOp::Write(RelationTuple::new(
            w.clone(),
            "attached",
            object(AuthzKind::Metastore, id(METASTORE)),
        )),
        TupleOp::Write(RelationTuple::new(user(who), "admin", w)),
    ]
}

#[test]
fn a_quiet_account_reads_cached_and_the_window_ends() {
    let clock = Arc::new(Now(Mutex::new(Utc::now())));
    let f = Freshness::new(clock.clone(), Duration::seconds(10));
    let (a, b) = (id(1), id(2));
    f.record(a, &create_workspace(10, "ada"));
    assert!(
        f.plan(b).is_quiet(),
        "another account's change never reaches"
    );
    assert!(!f.plan(a).is_quiet());
    f.record(a, &[]);
    *clock.0.lock().unwrap() += Duration::seconds(10);
    assert!(f.plan(a).is_quiet(), "the window has passed");
}

#[test]
fn a_new_workspace_refreshes_its_callers_and_leaves_the_rest_cached() {
    let plan = Plan::of(create_workspace(10, "ada"));
    let (new, old) = (id(10), id(11));
    // Calls from the new workspace: its own checks fresh, catalog-tree
    // checks after one refresh of metastore#acting.
    let gate = check("ada", "can_member", AuthzKind::Workspace, 10);
    assert_eq!(plan.read(&gate, new), Read::Fresh);
    let browse = check("ada", "can_browse", AuthzKind::Catalog, 50);
    assert_eq!(plan.read(&browse, new), Read::Refreshed);
    let conn = check("bob", "can_read_metadata", AuthzKind::Connection, 51);
    assert_eq!(plan.read(&conn, new), Read::Refreshed);
    // The metastore's own relations evaluate acting inline, past the
    // refreshed answer.
    let create = check("ada", "can_create_catalog", AuthzKind::Metastore, METASTORE);
    assert_eq!(plan.read(&create, new), Read::Fresh);
    assert_eq!(plan.read(&create, old), Read::Cached);
    assert_eq!(
        plan.refresh("ada", new),
        Some(RelationTuple::new(
            user("ada"),
            "acting",
            object(AuthzKind::Metastore, id(METASTORE))
        ))
    );
    // Workspace objects read fresh from anywhere (a job's workspace admin
    // needs no caller), the tokens object too.
    let job = check("ada", "can_view", AuthzKind::Job, 52);
    assert_eq!(plan.read(&job, old), Read::Fresh);
    // Calls from any other workspace: nothing they read changed.
    assert_eq!(plan.read(&browse, old), Read::Cached);
    let other_ws = check("ada", "can_member", AuthzKind::Workspace, 11);
    assert_eq!(plan.read(&other_ws, old), Read::Cached);
    assert_eq!(plan.read(&gate, old), Read::Fresh, "/me asks about it");
    assert_eq!(plan.refresh("ada", old), None);
}

#[test]
fn a_removal_from_a_workspace_reads_fresh_from_it() {
    let w = ws(10);
    let plan = Plan::of(vec![TupleOp::Delete(RelationTuple::new(
        user("bob"),
        "member",
        w,
    ))]);
    let browse = check("bob", "can_browse", AuthzKind::Catalog, 50);
    assert_eq!(plan.read(&browse, id(10)), Read::Fresh);
    assert_eq!(plan.refresh("bob", id(10)), None);
    // Only bob's checks read his tuple.
    let ada = check("ada", "can_browse", AuthzKind::Catalog, 50);
    assert_eq!(plan.read(&ada, id(10)), Read::Cached);
    // A detached workspace is not refreshed either.
    let mut changes = create_workspace(12, "ada");
    changes.push(TupleOp::Delete(RelationTuple::new(
        ws(12),
        "attached",
        object(AuthzKind::Metastore, id(METASTORE)),
    )));
    let plan = Plan::of(changes);
    assert_eq!(plan.read(&ada, id(12)), Read::Fresh);
}

#[test]
fn a_grant_reaches_its_securable_and_what_lies_below_it() {
    let grant = |kind, n| {
        Plan::of(vec![TupleOp::Write(RelationTuple::new(
            user("bob"),
            "g_select",
            object(kind, id(n)),
        ))])
    };
    let on_catalog = grant(AuthzKind::Catalog, 50);
    let calling = id(10);
    let read = |p: &Plan, kind, n| p.read(&check("bob", "can_select", kind, n), calling);
    assert_eq!(read(&on_catalog, AuthzKind::Catalog, 50), Read::Fresh);
    assert_eq!(read(&on_catalog, AuthzKind::Catalog, 51), Read::Cached);
    assert_eq!(read(&on_catalog, AuthzKind::Table, 60), Read::Fresh);
    assert_eq!(read(&on_catalog, AuthzKind::Connection, 61), Read::Cached);
    let on_table = grant(AuthzKind::Table, 60);
    assert_eq!(read(&on_table, AuthzKind::Table, 60), Read::Fresh);
    assert_eq!(read(&on_table, AuthzKind::Table, 62), Read::Cached);
    assert_eq!(read(&on_table, AuthzKind::Catalog, 50), Read::Cached);
    // A grant to a group reaches every user.
    let to_group = Plan::of(vec![TupleOp::Write(RelationTuple::new(
        format!("{}#member", object(AuthzKind::Group, id(7))),
        "g_select",
        object(AuthzKind::Table, id(60)),
    ))]);
    let ada = check("ada", "can_select", AuthzKind::Table, 60);
    assert_eq!(to_group.read(&ada, calling), Read::Fresh);
}

#[test]
fn group_and_account_changes_reach_every_check_of_their_user() {
    let member = Plan::of(vec![TupleOp::Write(RelationTuple::new(
        user("bob"),
        "member",
        object(AuthzKind::Group, id(7)),
    ))]);
    let bob = check("bob", "can_view", AuthzKind::Dashboard, 70);
    assert_eq!(member.read(&bob, id(10)), Read::Fresh);
    let ada = check("ada", "can_view", AuthzKind::Dashboard, 70);
    assert_eq!(member.read(&ada, id(10)), Read::Cached);
    let nested = Plan::of(vec![TupleOp::Write(RelationTuple::new(
        format!("{}#member", object(AuthzKind::Group, id(8))),
        "member",
        object(AuthzKind::Group, id(7)),
    ))]);
    assert_eq!(nested.read(&ada, id(10)), Read::Fresh);
    let isolated = Plan::of(vec![TupleOp::Write(RelationTuple::isolated(id(50)))]);
    let browse = check("ada", "can_browse", AuthzKind::Catalog, 50);
    assert_eq!(
        isolated.read(&browse, id(10)),
        Read::Fresh,
        "user:* is everyone"
    );
}

#[test]
fn unknown_types_and_floods_read_fresh() {
    let odd = Plan::of(vec![TupleOp::Write(RelationTuple::new(
        user("bob"),
        "g_x",
        "newtype:1",
    ))]);
    assert_eq!(
        odd.read(&check("bob", "can_view", AuthzKind::Dashboard, 1), id(1)),
        Read::Fresh
    );
    let clock = Arc::new(Now(Mutex::new(Utc::now())));
    let f = Freshness::new(clock, Duration::seconds(10));
    let many: Vec<TupleOp> = (0..=MAX_CHANGES as u128)
        .map(|n| {
            TupleOp::Write(RelationTuple::grant(
                "bob",
                "g_select",
                AuthzKind::Table,
                id(n),
            ))
        })
        .collect();
    f.record(id(1), &many);
    let ada = check("ada", "can_select", AuthzKind::Table, 99_999);
    assert_eq!(f.plan(id(1)).read(&ada, id(10)), Read::Fresh);
    assert_eq!(Plan::everything().read(&ada, id(10)), Read::Fresh);
}
