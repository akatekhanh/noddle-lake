//! Compute over the fakes: seeding and the recording drivers, the default
//! compute, job placement, admission and the compute tick.

use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use super::super::compute::CreateCompute;
use super::super::jobs::SubmitJob;
use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use crate::domain::compute::{
    Compute, ComputeKind, ComputeSize, ComputeState, Engine, Placement, RunMode,
};
use lake_catalog::application::permissions::RawChange;
use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

/// Computes the recording drivers use.
pub struct SeededCompute {
    /// A managed DuckDB job pool.
    pub managed: String,
    /// One to delete.
    pub spare: String,
    /// An attached Spark compute (inserted directly: the fake account has
    /// no add-on).
    pub attached: String,
}

fn managed(name: &str) -> CreateCompute {
    CreateCompute {
        name: name.into(),
        engine: "duckdb".into(),
        kind: "job_pool".into(),
        max_workers: Some(2),
        ..Default::default()
    }
}

fn attached_spark(owner: &str) -> Compute {
    let id = Uuid::new_v4();
    Compute {
        id,
        workspace_id: Tenant::dev().workspace_id,
        name: "spark-1".into(),
        engine: Engine::Spark,
        kind: ComputeKind::JobPool,
        run_mode: RunMode::Attached,
        placement: Placement::Classic,
        size: None,
        max_workers: 1,
        auto_stop_minutes: 0,
        state: ComputeState::Stopped,
        state_message: None,
        is_default: false,
        principal: Some(Compute::principal_name(id)),
        client_id: Some(Uuid::new_v4()),
        owner: owner.into(),
        created_at: Utc::now(),
        created_by: owner.into(),
        last_heartbeat_at: None,
    }
}

pub async fn seed_compute(h: &Harness) -> SeededCompute {
    let admin = int("admin");
    let s = &h.services.compute;
    let mut ids = Vec::new();
    for name in ["pool-1", "pool-2"] {
        let view = s.create(&admin, managed(name)).await.unwrap();
        ids.push(view.compute.id.to_string());
    }
    let attached = attached_spark("admin");
    h.mem
        .lock()
        .unwrap()
        .compute
        .computes
        .push(attached.clone());
    SeededCompute {
        managed: ids[0].clone(),
        spare: ids[1].clone(),
        attached: attached.id.to_string(),
    }
}

type Outcome = Option<Result<(), AppError>>;

/// Drivers of the compute operations for the recording test.
pub async fn drive_compute(h: &Harness, op: &str, p: &Principal, c: &SeededCompute) -> Outcome {
    let s = &h.services.compute;
    let use_bob = vec![RawChange {
        principal: "bob".into(),
        add: vec!["CAN_USE".into()],
        remove: vec![],
    }];
    Some(match op {
        "listEngines" => s.engines(p).await.map(drop),
        "listComputes" => s.list(p, None, None).await.map(drop),
        "createCompute" => s.create(p, managed("pool-9")).await.map(drop),
        "getCompute" => s.get(p, &c.managed).await.map(drop),
        "updateCompute" => {
            let req = super::super::compute::UpdateCompute {
                auto_stop_minutes: Some(10),
                ..Default::default()
            };
            s.update(p, &c.managed, req).await.map(drop)
        }
        "deleteCompute" => s.delete(p, &c.spare).await,
        "getComputePermissions" => s.get_permissions(p, &c.managed).await.map(drop),
        "updateComputePermissions" => s.update_permissions(p, &c.managed, use_bob).await.map(drop),
        "startCompute" => s.start(p, &c.managed).await.map(drop),
        "stopCompute" => s.stop(p, &c.managed).await.map(drop),
        "getComputeConnection" => s.connection(p, &c.attached).await.map(drop),
        "rotateComputeSecret" => s.rotate_secret(p, &c.attached).await.map(drop),
        "getComputeHealth" => s.health(p, &c.managed, None).await.map(drop),
        _ => return None,
    })
}

fn state_of(h: &Harness, id: &str) -> ComputeState {
    let mem = h.mem.lock().unwrap();
    let c = mem.compute.computes.iter().find(|c| c.id.to_string() == id);
    c.map(|c| c.state).unwrap()
}

// covers("AC-COMP-01")
#[tokio::test]
async fn jobs_run_on_the_default_compute_which_starts_on_the_first_job() {
    let h = harness();
    let _ = seed(&h).await;
    let admin = int("admin");
    let all = h.services.compute.list(&admin, None, None).await.unwrap();
    let default = all.iter().find(|v| v.compute.is_default).unwrap();
    assert_eq!(default.compute.engine, Engine::Duckdb);
    assert_eq!(default.compute.placement, Placement::Serverless);
    assert_eq!(default.compute.state, ComputeState::Starting);
    assert!(default.queued_jobs >= 1, "the seeded jobs wait on it");
    h.services.compute.tick().await.unwrap();
    let id = default.compute.id.to_string();
    assert_eq!(state_of(&h, &id), ComputeState::Running);
}

// covers("AC-COMP-01")
#[tokio::test]
async fn a_named_compute_needs_can_use_and_starts_when_a_job_is_queued() {
    let h = harness();
    let c = seed(&h).await.compute;
    assert_eq!(state_of(&h, &c.managed), ComputeState::Stopped);
    let job = SubmitJob {
        kind: "sql".into(),
        max_attempts: None,
        payload: json!({"catalog": "c", "sql": "SELECT 1"}),
    };
    let p = ext("eve");
    h.services
        .jobs
        .submit_on(&p, job.clone(), Some(&c.managed))
        .await
        .unwrap();
    assert_eq!(state_of(&h, &c.managed), ComputeState::Starting);
    let attached = h.services.jobs.submit_on(&p, job, Some(&c.attached)).await;
    assert!(matches!(attached, Err(AppError::InvalidParameter(_))));
}

#[tokio::test]
async fn stop_waits_and_an_idle_compute_stops_by_itself() {
    let h = harness();
    let c = seed(&h).await.compute;
    let admin = int("admin");
    let s = &h.services.compute;
    s.start(&admin, &c.managed).await.unwrap();
    s.tick().await.unwrap();
    assert_eq!(state_of(&h, &c.managed), ComputeState::Running);
    {
        let mut mem = h.mem.lock().unwrap();
        let entry = mem.compute.computes.iter_mut();
        for x in entry.filter(|x| x.id.to_string() == c.managed) {
            x.created_at = Utc::now() - Duration::minutes(31);
        }
    }
    s.tick().await.unwrap();
    assert_eq!(state_of(&h, &c.managed), ComputeState::Stopping);
    s.tick().await.unwrap();
    assert_eq!(state_of(&h, &c.managed), ComputeState::Stopped);
}

// covers("AC-COMP-02")
#[tokio::test]
async fn sizes_and_workers_are_checked_on_create_and_update() {
    let h = harness();
    let _ = seed(&h).await;
    let admin = int("admin");
    let s = &h.services.compute;
    let mut big = managed("big");
    big.max_workers = Some(17);
    let refused = s.create(&admin, big).await;
    assert!(matches!(refused, Err(AppError::InvalidParameter(_))));
    let mut sized = managed("sized");
    sized.size = Some(ComputeSize::Large.as_str().into());
    let view = s.create(&admin, sized).await.unwrap();
    assert_eq!(view.compute.size, Some(ComputeSize::Large));
    let spark = CreateCompute {
        name: "spark".into(),
        engine: "spark".into(),
        kind: "job_pool".into(),
        run_mode: Some("attached".into()),
        ..Default::default()
    };
    let denied = s.create(&admin, spark).await;
    assert!(matches!(denied, Err(AppError::PermissionDenied(_))));
}

/// Stopped computes hold no workers; starting one past the account's
/// worker quota is refused.
#[tokio::test]
async fn the_worker_quota_counts_computes_that_are_on() {
    let h = harness();
    let _ = seed(&h).await;
    let admin = int("admin");
    let s = &h.services.compute;
    let mut ids = vec![];
    for i in 0..6 {
        let mut big = managed(&format!("q{i}"));
        big.max_workers = Some(16);
        ids.push(s.create(&admin, big).await.unwrap().compute.id.to_string());
    }
    // The seeded computes are stopped and the default is outside the
    // quota: 4 x 16 fills the quota of 64.
    for id in &ids[..4] {
        s.start(&admin, id).await.unwrap();
    }
    let account = lake_kernel::domain::Tenant::dev().account_id;
    let used = h.services.tenancy.usage(account).await.unwrap();
    assert_eq!(used.running_workers, 64, "Account.usage.running_workers");
    let over = s.start(&admin, &ids[4]).await;
    assert!(
        matches!(over, Err(AppError::ResourceExhausted(_))),
        "{over:?}"
    );
    s.stop(&admin, &ids[0]).await.unwrap();
    s.tick().await.unwrap();
    s.start(&admin, &ids[4]).await.unwrap();
}

#[tokio::test]
async fn attached_secrets_authenticate_and_are_shown_once() {
    let h = harness();
    let c = seed(&h).await.compute;
    let admin = int("admin");
    let s = &h.services.compute;
    let issued = s.rotate_secret(&admin, &c.attached).await.unwrap();
    let token = format!("{}:{}", issued.client_id, issued.client_secret);
    // The account has no Spark add-on in the fakes: authentication refuses.
    let refused = s.authenticate(&token).await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    let wrong = format!("{}:nls_wrong", issued.client_id);
    assert!(matches!(
        s.authenticate(&wrong).await,
        Err(AppError::Unauthenticated(_))
    ));
    let conn = s.connection(&admin, &c.attached).await.unwrap();
    assert!(
        conn.properties
            .values()
            .all(|v| !v.contains(&issued.client_secret))
    );
    assert_eq!(conn.principal, format!("compute-{}", c.attached));
}
