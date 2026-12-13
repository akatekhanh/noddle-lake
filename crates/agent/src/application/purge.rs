//! The data plane's half of an account purge (ADR-039): one job per
//! workspace deletes the managed storage the control plane names and the
//! workspace's serving database, so nothing of a purged tenant stays in
//! the plane. Every step is idempotent (an empty prefix or a missing
//! database is fine), so a job retried after a crash finishes the work.
//!
//! Jobs of kind `workspace_purge` (agent.proto WorkspacePurge) reach
//! `PurgeJobs::run` through the executor; the control plane offers them
//! only to agents that announce the kind in Hello.

use super::executor::{StepFailure, fatal, transient};
use crate::domain::job::ClaimedJob;
use crate::domain::purge::{PurgePlan, PurgeRuleError, WorkspacePurgeSpec, plan};
use crate::domain::system::SYSTEM_PRINCIPAL;
use crate::ports::purge::{PrefixStore, ServingPurge};
use crate::ports::{ServingError, StorageError};
use std::sync::Arc;

/// What a workspace purge removed (CompleteJob `result_json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspacePurgeOutcome {
    /// Prefixes emptied, after collapsing nested ones.
    pub prefixes: usize,
    /// Objects deleted under them (a retry counts only what was left).
    pub objects_removed: u64,
    /// The serving database, reader and staging tables are gone.
    pub serving_dropped: bool,
}

impl WorkspacePurgeOutcome {
    /// The job's summary: `{"prefixes", "objects_removed", "serving_dropped"}`.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "prefixes": self.prefixes,
            "objects_removed": self.objects_removed,
            "serving_dropped": self.serving_dropped,
        })
    }

    /// `{"prefixes": n, "objects_removed": n, "serving_dropped": bool}`.
    pub fn result_json(&self) -> String {
        self.summary().to_string()
    }
}

/// What the executor runs workspace_purge jobs with.
#[derive(Clone)]
pub struct PurgeJobs {
    /// The plane's own bucket and its objects; None when this agent holds
    /// no storage identity (saas: the control plane deletes managed storage
    /// itself), and a job naming a prefix is then refused.
    pub storage: Option<(String, Arc<dyn PrefixStore>)>,
    pub serving: Arc<dyn ServingPurge>,
}

/// A store that is never reached: an agent without a storage identity
/// refuses every prefix before listing.
struct NoStorage;

#[async_trait::async_trait]
impl PrefixStore for NoStorage {
    async fn list_page(
        &self,
        prefix: &str,
        _: Option<&str>,
    ) -> Result<crate::ports::purge::KeyPage, StorageError> {
        Err(StorageError(format!(
            "{prefix}: this agent holds no storage identity"
        )))
    }
    async fn delete_all(&self, _: &[String]) -> Result<(), StorageError> {
        Err(StorageError("this agent holds no storage identity".into()))
    }
}

impl PurgeJobs {
    /// Run one claimed workspace_purge job. A refusal (a prefix outside the
    /// tenant, a spec that does not match the job) fails it for good with
    /// nothing deleted; a storage or serving failure is retried.
    pub(super) async fn run(&self, job: &ClaimedJob) -> Result<serde_json::Value, StepFailure> {
        let spec = job
            .spec
            .workspace_purge
            .as_ref()
            .ok_or_else(|| fatal("workspace_purge job carries no WorkspacePurge"))?;
        if job.spec.run_as != SYSTEM_PRINCIPAL {
            return Err(fatal(
                "workspace_purge jobs run as the principal system only",
            ));
        }
        if spec.workspace_id.to_string() != job.spec.workspace_id {
            return Err(fatal("WorkspacePurge names another workspace than its job"));
        }
        let (bucket, store): (&str, &dyn PrefixStore) = match &self.storage {
            Some((bucket, store)) => (bucket, store.as_ref()),
            None if spec.storage_prefixes.is_empty() => ("", &NoStorage),
            None => {
                return Err(fatal(
                    "INVALID_PARAMETER_VALUE: this agent holds no storage identity, so it deletes no storage prefix",
                ));
            }
        };
        match run_workspace_purge(spec, bucket, store, self.serving.as_ref()).await {
            Ok(outcome) => Ok(outcome.summary()),
            Err(PurgeError::Refused(e)) => Err(fatal(e)),
            Err(e) => Err(transient(e)),
        }
    }
}

/// Why a workspace purge stopped. A refusal deleted nothing; a storage or
/// serving failure may have deleted part, and a retry continues.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PurgeError {
    /// The spec names something outside the tenant; nothing was deleted.
    #[error(transparent)]
    Refused(#[from] PurgeRuleError),
    /// Listing or deleting objects failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// Dropping the serving database or reader failed.
    #[error(transparent)]
    Serving(#[from] ServingError),
}

/// Purge one workspace from this data plane: validate the spec against the
/// plane's own `bucket` (a refusal fails the whole job before anything is
/// deleted), delete every object under each prefix, then drop the serving
/// database, its reader and its staging tables when asked.
pub async fn run_workspace_purge(
    spec: &WorkspacePurgeSpec,
    bucket: &str,
    storage: &dyn PrefixStore,
    serving: &dyn ServingPurge,
) -> Result<WorkspacePurgeOutcome, PurgeError> {
    let PurgePlan {
        prefixes,
        serving: database,
    } = plan(spec, bucket)?;
    let mut outcome = WorkspacePurgeOutcome {
        prefixes: prefixes.len(),
        ..WorkspacePurgeOutcome::default()
    };
    for prefix in &prefixes {
        outcome.objects_removed += empty_prefix(prefix, storage).await?;
    }
    if let Some(database) = database {
        serving.drop_workspace(&database).await?;
        outcome.serving_dropped = true;
    }
    Ok(outcome)
}

/// Delete every object under `prefix`, page by page; returns how many.
/// A listed location outside the prefix stops the purge (the store answered
/// for something it was not asked).
async fn empty_prefix(prefix: &str, storage: &dyn PrefixStore) -> Result<u64, PurgeError> {
    let mut removed = 0u64;
    let mut token: Option<String> = None;
    loop {
        let page = storage.list_page(prefix, token.as_deref()).await?;
        if let Some(stray) = page.locations.iter().find(|l| !l.starts_with(prefix)) {
            let message = format!("listing {prefix} returned {stray}, outside it");
            return Err(StorageError(message).into());
        }
        storage.delete_all(&page.locations).await?;
        removed += page.locations.len() as u64;
        match page.next {
            Some(next) if token.as_deref() == Some(next.as_str()) => {
                let message = format!("listing {prefix} did not advance");
                return Err(StorageError(message).into());
            }
            Some(next) => token = Some(next),
            None => return Ok(removed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::serving::WorkspaceDatabase;
    use crate::ports::purge::KeyPage;
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use uuid::Uuid;

    /// Objects by location, listed two per page; `stray` adds a location
    /// outside every prefix to each listing.
    #[derive(Default)]
    struct Bucket {
        objects: Mutex<BTreeSet<String>>,
        deleted: Mutex<Vec<String>>,
        stray: bool,
        broken: bool,
    }

    #[async_trait::async_trait]
    impl PrefixStore for Bucket {
        async fn list_page(
            &self,
            prefix: &str,
            token: Option<&str>,
        ) -> Result<KeyPage, StorageError> {
            let objects = self.objects.lock().unwrap();
            let after = token.unwrap_or("");
            let mut under: Vec<String> = objects
                .iter()
                .filter(|o| o.starts_with(prefix) && o.as_str() > after)
                .take(2)
                .cloned()
                .collect();
            let next = (under.len() == 2).then(|| under[1].clone());
            if self.stray {
                under.push("s3://lake/elsewhere/x".into());
            }
            Ok(KeyPage {
                locations: under,
                next,
            })
        }

        async fn delete_all(&self, locations: &[String]) -> Result<(), StorageError> {
            if self.broken {
                return Err(StorageError("unreachable".into()));
            }
            self.deleted
                .lock()
                .unwrap()
                .extend(locations.iter().cloned());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Serving(Mutex<Vec<WorkspaceDatabase>>);

    #[async_trait::async_trait]
    impl ServingPurge for Serving {
        async fn drop_workspace(
            &self,
            workspace: &WorkspaceDatabase,
        ) -> Result<usize, ServingError> {
            self.0.lock().unwrap().push(workspace.clone());
            Ok(1)
        }
    }

    fn spec(prefixes: Vec<String>, serving: bool) -> WorkspacePurgeSpec {
        WorkspacePurgeSpec {
            account_id: Uuid::from_u128(1),
            workspace_id: Uuid::from_u128(2),
            storage_prefixes: prefixes,
            serving,
        }
    }

    fn root() -> String {
        format!("s3://lake/accounts/{}/", Uuid::from_u128(1))
    }

    fn bucket_with(names: &[&str]) -> Bucket {
        let bucket = Bucket::default();
        let mut objects = bucket.objects.lock().unwrap();
        for name in names {
            objects.insert(format!("{}{name}", root()));
        }
        objects.insert("s3://lake/accounts/other/kept".into());
        drop(objects);
        bucket
    }

    #[tokio::test]
    async fn every_object_under_each_prefix_goes_and_serving_drops() {
        let bucket = bucket_with(&["a", "b", "c/d", "e"]);
        let serving = Serving::default();
        let nested = format!("{}c/", root());
        let s = spec(vec![root(), nested, root()], true);
        let outcome = run_workspace_purge(&s, "lake", &bucket, &serving)
            .await
            .unwrap();
        assert_eq!(
            outcome,
            WorkspacePurgeOutcome {
                prefixes: 1,
                objects_removed: 4,
                serving_dropped: true
            }
        );
        let deleted = bucket.deleted.lock().unwrap();
        assert_eq!(deleted.len(), 4);
        assert!(deleted.iter().all(|d| d.starts_with(&root())));
        let dropped = serving.0.lock().unwrap();
        assert_eq!(
            dropped[0].database,
            format!("ws_{}", Uuid::from_u128(2).simple())
        );
        let json: serde_json::Value = serde_json::from_str(&outcome.result_json()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"prefixes": 1, "objects_removed": 4, "serving_dropped": true})
        );
    }

    #[tokio::test]
    async fn an_empty_purge_and_an_empty_prefix_are_fine() {
        let (bucket, serving) = (Bucket::default(), Serving::default());
        let outcome = run_workspace_purge(&spec(vec![root()], false), "lake", &bucket, &serving)
            .await
            .unwrap();
        assert_eq!(outcome.objects_removed, 0);
        assert!(!outcome.serving_dropped);
        assert!(
            serving.0.lock().unwrap().is_empty(),
            "serving was not asked"
        );
    }

    #[tokio::test]
    async fn a_refused_prefix_deletes_nothing() {
        let bucket = bucket_with(&["a"]);
        let serving = Serving::default();
        let s = spec(vec![root(), "s3://lake/accounts/".into()], true);
        let r = run_workspace_purge(&s, "lake", &bucket, &serving).await;
        assert!(matches!(r, Err(PurgeError::Refused(_))), "{r:?}");
        let r = run_workspace_purge(&spec(vec![root()], true), "other", &bucket, &serving).await;
        assert!(matches!(r, Err(PurgeError::Refused(_))), "{r:?}");
        assert!(bucket.deleted.lock().unwrap().is_empty());
        assert!(serving.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_stray_listing_or_a_failed_delete_stops_the_purge() {
        let stray = Bucket {
            stray: true,
            ..bucket_with(&["a"])
        };
        let serving = Serving::default();
        let s = spec(vec![root()], true);
        let r = run_workspace_purge(&s, "lake", &stray, &serving).await;
        assert!(matches!(r, Err(PurgeError::Storage(_))), "{r:?}");
        assert!(stray.deleted.lock().unwrap().is_empty());
        let broken = Bucket {
            broken: true,
            ..bucket_with(&["a"])
        };
        let r = run_workspace_purge(&s, "lake", &broken, &serving).await;
        assert!(matches!(r, Err(PurgeError::Storage(_))), "{r:?}");
        assert!(
            serving.0.lock().unwrap().is_empty(),
            "serving waits for storage"
        );
    }
}
