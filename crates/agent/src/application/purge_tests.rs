//! workspace_purge jobs through the dispatcher and the executor, against an
//! in-memory bucket and serving engine (ADR-039).

use super::dispatcher::{Action, Dispatcher};
use super::executor::JobExecutor;
use super::protocol::{Inbound, Outbound};
use super::purge::PurgeJobs;
use super::tests::{NoProgress, executor, no_cancel, spec};
use crate::domain::job::{ClaimedJob, JobKind, JobOutcome};
use crate::domain::purge::WorkspacePurgeSpec;
use crate::domain::serving::WorkspaceDatabase;
use crate::ports::purge::{KeyPage, PrefixStore, ServingPurge};
use crate::ports::{ServingError, StorageError};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const WS: &str = "0b1c2d3e-0000-4000-8000-00000000abcd";

fn account() -> Uuid {
    Uuid::from_u128(0xacc)
}

fn root() -> String {
    format!("s3://plane/accounts/{}/", account())
}

#[derive(Default)]
struct Bucket(Mutex<BTreeSet<String>>);

#[async_trait::async_trait]
impl PrefixStore for Bucket {
    async fn list_page(&self, prefix: &str, _: Option<&str>) -> Result<KeyPage, StorageError> {
        let objects = self.0.lock().unwrap();
        let locations = objects
            .iter()
            .filter(|o| o.starts_with(prefix))
            .cloned()
            .collect();
        Ok(KeyPage {
            locations,
            next: None,
        })
    }
    async fn delete_all(&self, locations: &[String]) -> Result<(), StorageError> {
        let mut objects = self.0.lock().unwrap();
        for l in locations {
            objects.remove(l);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Serving(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl ServingPurge for Serving {
    async fn drop_workspace(&self, w: &WorkspaceDatabase) -> Result<usize, ServingError> {
        self.0.lock().unwrap().push(w.database.clone());
        Ok(0)
    }
}

struct World {
    bucket: Arc<Bucket>,
    serving: Arc<Serving>,
}

impl World {
    fn new() -> Self {
        let bucket = Arc::new(Bucket::default());
        let mut objects = bucket.0.lock().unwrap();
        objects.insert(format!("{}t/data/0.parquet", root()));
        objects.insert(format!("{}t/metadata/1.json", root()));
        objects.insert("s3://plane/accounts/other/kept".into());
        drop(objects);
        World {
            bucket,
            serving: Arc::default(),
        }
    }

    fn jobs(&self, storage: bool) -> PurgeJobs {
        let store: Arc<dyn PrefixStore> = self.bucket.clone();
        PurgeJobs {
            storage: storage.then(|| ("plane".to_string(), store)),
            serving: self.serving.clone(),
        }
    }

    fn executor(&self, storage: bool) -> JobExecutor {
        executor(Default::default(), Arc::default()).with_purge(self.jobs(storage))
    }

    fn left(&self) -> usize {
        self.bucket.0.lock().unwrap().len()
    }
}

fn purge_job(prefixes: Vec<String>) -> ClaimedJob {
    let mut s = spec(JobKind::WorkspacePurge);
    s.run_as = "system".into();
    s.serve_copy = None;
    s.workspace_purge = Some(WorkspacePurgeSpec {
        account_id: account(),
        workspace_id: Uuid::parse_str(WS).unwrap(),
        storage_prefixes: prefixes,
        serving: true,
    });
    ClaimedJob {
        job_id: "p1".into(),
        attempt: 1,
        spec: s,
    }
}

async fn run(ex: &JobExecutor, job: &ClaimedJob) -> JobOutcome {
    ex.execute(job, no_cancel(), &NoProgress).await
}

#[test]
fn the_kind_is_announced_and_claimed_only_with_purge_tools() {
    let w = World::new();
    let bare = executor(Default::default(), Arc::default());
    assert!(!bare.kinds().contains(&JobKind::WorkspacePurge));
    let kinds = w.executor(false).kinds();
    assert!(kinds.contains(&JobKind::WorkspacePurge));
    let mut d = Dispatcher::new(1, "t").with_kinds(kinds);
    let Outbound::Hello { capabilities, .. } = d.hello() else {
        panic!("hello")
    };
    assert!(capabilities.contains(&JobKind::WorkspacePurge));
    let offer = Inbound::Offer {
        job_id: "p1".into(),
        kind: "workspace_purge".into(),
    };
    let claim = d.on_message(offer);
    assert_eq!(
        claim,
        vec![Action::Send(Outbound::Claim {
            job_id: "p1".into()
        })]
    );
    let mut old = Dispatcher::new(1, "t").with_kinds(bare.kinds());
    let offer = Inbound::Offer {
        job_id: "p2".into(),
        kind: "workspace_purge".into(),
    };
    assert!(old.on_message(offer).is_empty());
}

#[tokio::test]
async fn a_claimed_purge_runs_and_completes_with_its_result() {
    let w = World::new();
    let ex = w.executor(true);
    let job = purge_job(vec![root()]);
    let mut d = Dispatcher::new(1, "t").with_kinds(ex.kinds());
    d.on_message(Inbound::Offer {
        job_id: "p1".into(),
        kind: "workspace_purge".into(),
    });
    let started = d.on_message(Inbound::ClaimResult {
        job_id: "p1".into(),
        granted: true,
        job: Some(Box::new(job.clone())),
    });
    assert!(matches!(started.as_slice(), [Action::Start(_)]));
    let outcome = run(&ex, &job).await;
    let Some(Outbound::Complete { result_json, .. }) = d.on_finished("p1", outcome) else {
        panic!("not completed")
    };
    let result: serde_json::Value = serde_json::from_str(&result_json).unwrap();
    assert_eq!(
        result,
        serde_json::json!({"prefixes": 1, "objects_removed": 2, "serving_dropped": true})
    );
    assert_eq!(w.left(), 1, "only the other account's object is left");
    let db = WorkspaceDatabase::for_workspace(WS).unwrap().database;
    assert_eq!(*w.serving.0.lock().unwrap(), vec![db]);
    // A retry finds nothing left and still succeeds.
    let again = run(&ex, &job).await;
    assert!(
        matches!(again, JobOutcome::Succeeded { ref summary } if summary["objects_removed"] == 0)
    );
}

#[tokio::test]
async fn a_refused_spec_fails_for_good_and_deletes_nothing() {
    let w = World::new();
    let ex = w.executor(true);
    let other = format!("s3://plane/accounts/{}/", Uuid::from_u128(7));
    let cases = [
        purge_job(vec![root(), other]),
        purge_job(vec![format!("s3://elsewhere/accounts/{}/", account())]),
    ];
    for job in cases {
        let JobOutcome::Failed { error, retryable } = run(&ex, &job).await else {
            panic!("not refused")
        };
        assert!(error.starts_with("INVALID_PARAMETER_VALUE"), "{error}");
        assert!(!retryable);
    }
    let mut as_alice = purge_job(vec![root()]);
    as_alice.spec.run_as = "alice".into();
    assert!(matches!(
        run(&ex, &as_alice).await,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    let mut elsewhere = purge_job(vec![root()]);
    elsewhere.spec.workspace_id = "00000000-0000-0000-0000-000000000009".into();
    assert!(matches!(
        run(&ex, &elsewhere).await,
        JobOutcome::Failed {
            retryable: false,
            ..
        }
    ));
    assert_eq!(w.left(), 3);
    assert!(w.serving.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_a_storage_identity_only_serving_is_purged() {
    let w = World::new();
    let ex = w.executor(false);
    let JobOutcome::Failed { error, retryable } = run(&ex, &purge_job(vec![root()])).await else {
        panic!("a prefix needs a storage identity")
    };
    assert!(
        error.contains("no storage identity") && !retryable,
        "{error}"
    );
    assert!(w.serving.0.lock().unwrap().is_empty());
    let outcome = run(&ex, &purge_job(Vec::new())).await;
    let JobOutcome::Succeeded { summary } = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(summary["serving_dropped"], true);
    assert_eq!(w.left(), 3);
}
