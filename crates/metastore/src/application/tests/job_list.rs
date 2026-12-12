//! listJobs and the job views over the fakes: CAN_VIEW filtering, the
//! job -> workspace link, workspace isolation, paging, state filter, payload, caller_level.

use chrono::Duration;
use serde_json::json;
use uuid::Uuid;

use super::super::jobs::{ListJobs, SubmitJob};
use super::fakes::{Harness, harness};
use super::int;
use crate::domain::{AclLevel, JobView};
use lake_kernel::application::AppError;
use lake_kernel::application::PageRequest;
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, Tenant, TupleOp};

fn deny(h: &Harness, relations: &[&str]) {
    let mut denied = h.authz.denied.lock().unwrap();
    denied.extend(relations.iter().map(|r| r.to_string()));
}

fn deny_on(h: &Harness, relation: &str, job: Uuid) {
    let on = object(AuthzKind::Job, job);
    h.authz
        .denied_on
        .lock()
        .unwrap()
        .push((relation.to_string(), on));
}

/// Submit `n` transform jobs as `p`, one second apart; ids oldest first.
async fn submit(h: &Harness, p: &Principal, n: usize) -> Vec<Uuid> {
    let mut ids = Vec::new();
    for i in 0..n {
        *h.clock.0.lock().unwrap() += Duration::seconds(1);
        let req = SubmitJob {
            kind: "transform".into(),
            max_attempts: None,
            payload: json!({ "n": i }),
        };
        ids.push(h.services.jobs.submit(p, req).await.unwrap().job.id);
    }
    ids
}

fn page(max: i64, token: Option<String>) -> ListJobs {
    ListJobs {
        state: None,
        page: PageRequest {
            max_results: Some(max),
            page_token: token,
        },
    }
}

/// Every page of listJobs; also how many pages were empty but continued.
async fn all_pages(h: &Harness, p: &Principal, max: i64) -> (Vec<JobView>, usize) {
    let (mut seen, mut token, mut empty) = (Vec::new(), None, 0);
    loop {
        let (items, next) = h.services.jobs.list(p, page(max, token)).await.unwrap();
        if items.is_empty() && next.is_some() {
            empty += 1;
        }
        seen.extend(items);
        match next {
            Some(t) => token = Some(t),
            None => return (seen, empty),
        }
    }
}

fn ids(views: &[JobView]) -> Vec<Uuid> {
    views.iter().map(|v| v.job.id).collect()
}

// covers("AC-LIST-01")
#[tokio::test]
async fn can_view_holders_page_through_exactly_their_jobs_newest_first() {
    let h = harness();
    let jobs = submit(&h, &int("alice"), 6).await;
    deny(&h, &["can_manage"]);
    for i in [0, 1, 2, 4] {
        deny_on(&h, "can_view", jobs[i]);
    }
    deny_on(&h, "can_manage_run", jobs[3]);

    let (seen, empty) = all_pages(&h, &int("bob"), 1).await;
    assert_eq!(ids(&seen), [jobs[5], jobs[3]], "newest first, nothing else");
    assert!(
        empty > 0,
        "a filtered-out stretch still continues the listing"
    );
    let levels: Vec<_> = seen.iter().map(|v| v.caller_level).collect();
    assert_eq!(
        levels,
        [Some(AclLevel::CanManageRun), Some(AclLevel::CanView)]
    );
    assert_eq!(seen[0].payload(), json!({ "n": 5 }));
}

// covers("AC-WS-01")
#[tokio::test]
async fn listing_asks_only_can_view_and_never_crosses_workspaces() {
    let h = harness();
    let mine = submit(&h, &int("alice"), 3).await;
    let elsewhere = Tenant {
        workspace_id: Uuid::from_u128(99),
        ..Tenant::dev()
    };
    let theirs = submit(&h, &Principal::new("carol", elsewhere, false), 2).await;
    h.authz.take();

    let (seen, _) = all_pages(&h, &int("admin"), 0).await;
    let mut expected = mine.clone();
    expected.reverse();
    assert_eq!(ids(&seen), expected);
    assert!(seen.iter().all(|v| !theirs.contains(&v.job.id)));
    let asked: Vec<_> = h
        .authz
        .take()
        .into_iter()
        .map(|c| (c.object_type, c.relation))
        .collect();
    assert!(
        asked.iter().any(|(t, _)| t == "job")
            && asked
                .iter()
                .all(|(t, r)| r != "can_workspace_admin" && (t != "job" || r == "can_view")),
        "one rule decides: {asked:?}"
    );

    deny(&h, &["can_view"]);
    let (seen, _) = all_pages(&h, &int("alice"), 0).await;
    assert!(seen.is_empty(), "without CAN_VIEW nothing shows");
}

/// The job -> workspace tuple is what gives a WORKSPACE_ADMIN of the job's
/// workspace CAN_MANAGE (authz/model.fga); it commits with the job.
#[tokio::test]
async fn a_submitted_job_is_linked_to_its_workspace_through_the_outbox() {
    let h = harness();
    h.mem.lock().unwrap().outbox.clear();
    let alice = int("alice");
    let job = submit(&h, &alice, 1).await[0];
    let link = RelationTuple::workspace(AuthzKind::Job, job, alice.tenant.workspace_id);
    let owner = RelationTuple::owner(&alice.name, AuthzKind::Job, job);
    let outbox = h.mem.lock().unwrap().outbox.clone();
    // The rest links the workspace default compute, created on first use.
    assert_eq!(outbox[..2], [TupleOp::Write(owner), TupleOp::Write(link)]);
}

#[tokio::test]
async fn owners_read_their_level_and_payload_on_every_job_route() {
    let h = harness();
    let alice = int("alice");
    let jobs = submit(&h, &alice, 2).await;
    let id = jobs[0].to_string();
    let got = h.services.jobs.get(&alice, &id).await.unwrap();
    assert_eq!(got.caller_level, Some(AclLevel::IsOwner));
    assert_eq!(got.payload(), json!({ "n": 0 }));

    deny(&h, &["can_manage"]);
    let got = h.services.jobs.get(&int("bob"), &id).await.unwrap();
    assert_eq!(got.caller_level, Some(AclLevel::CanManageRun));
    let cancelled = h.services.jobs.cancel(&int("bob"), &id).await.unwrap();
    assert_eq!(cancelled.caller_level, Some(AclLevel::CanManageRun));
}

#[tokio::test]
async fn the_state_filter_and_bad_input() {
    let h = harness();
    let alice = int("alice");
    let jobs = submit(&h, &alice, 3).await;
    h.services
        .jobs
        .cancel(&alice, &jobs[1].to_string())
        .await
        .unwrap();
    let req = ListJobs {
        state: Some("cancelled".into()),
        ..Default::default()
    };
    let (only, next) = h.services.jobs.list(&alice, req).await.unwrap();
    assert_eq!((ids(&only), next), (vec![jobs[1]], None));

    for (state, token) in [(Some("done"), None), (None, Some("bm9wZQ"))] {
        let req = ListJobs {
            state: state.map(String::from),
            page: PageRequest {
                max_results: None,
                page_token: token.map(String::from),
            },
        };
        let err = h.services.jobs.list(&alice, req).await.unwrap_err();
        assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    }
}
