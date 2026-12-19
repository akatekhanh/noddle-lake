//! Fakes of the non-repository ports.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::Mem;
use crate::domain::{DataTokenClaims, Job, JobKind, JobStatus, JobTokenClaims};
use crate::ports::{AgentDirectory, Completion, JobLock, JobQueue, LockWait, TokenSigner};
use lake_catalog::ports::{
    CredentialRequest, CredentialVendor, MetadataStore, StorageKeys, VendedCredential,
};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{RelationTuple, Tenant};
use lake_kernel::ports::{Authorizer, Clock, Consistency, IdGenerator};

/// One authorization call as the fake saw it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Call {
    pub filter: bool,
    pub object_type: String,
    pub object: String,
    pub relation: String,
}

/// Records every call; allows everything unless a relation is denied.
#[derive(Default)]
pub struct RecordingAuthorizer {
    pub calls: Mutex<Vec<Call>>,
    /// Explain questions (not checks), with the subject asked about.
    pub explained: Mutex<Vec<(String, Call)>>,
    /// How many explain calls (batches) were made.
    pub explain_batches: Mutex<usize>,
    pub denied: Mutex<Vec<String>>,
    /// (relation, object) pairs denied on one object only.
    pub denied_on: Mutex<Vec<(String, String)>>,
    pub consistency: Mutex<Vec<Consistency>>,
    /// Tuples re-evaluated past the caches (Authorizer::refresh).
    pub refreshed: Mutex<Vec<RelationTuple>>,
}

impl RecordingAuthorizer {
    fn record(
        &self,
        t: &RelationTuple,
        ctx: &[RelationTuple],
        filter: bool,
        c: Consistency,
    ) -> bool {
        // Every check carries the caller's workspace as a contextual tuple.
        assert!(
            matches!(ctx, [c] if c.relation == "caller" && c.object.starts_with("workspace:")),
            "missing caller context on {t:?}: {ctx:?}"
        );
        let object_type = t.object.split(':').next().unwrap_or_default().to_string();
        self.calls.lock().unwrap().push(Call {
            filter,
            object_type,
            object: t.object.clone(),
            relation: t.relation.clone(),
        });
        self.consistency.lock().unwrap().push(c);
        self.grants(t)
    }
    /// Whether the fake grants `t`: not denied by relation nor on its object.
    fn grants(&self, t: &RelationTuple) -> bool {
        let on = (t.relation.clone(), t.object.clone());
        !self.denied.lock().unwrap().contains(&t.relation)
            && !self.denied_on.lock().unwrap().contains(&on)
    }
    pub fn take(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

#[async_trait]
impl Authorizer for RecordingAuthorizer {
    async fn check(
        &self,
        _account: Uuid,
        t: &RelationTuple,
        ctx: &[RelationTuple],
        c: Consistency,
    ) -> AppResult<bool> {
        Ok(self.record(t, ctx, false, c))
    }
    async fn batch_check(
        &self,
        _account: Uuid,
        ts: &[RelationTuple],
        ctx: &[RelationTuple],
        c: Consistency,
    ) -> AppResult<Vec<bool>> {
        Ok(ts.iter().map(|t| self.record(t, ctx, true, c)).collect())
    }
    async fn explain(
        &self,
        _account: Uuid,
        ts: &[RelationTuple],
        ctx: &[RelationTuple],
        _c: Consistency,
    ) -> AppResult<Vec<bool>> {
        assert!(
            matches!(ctx, [c] if c.relation == "caller" && ts.iter().all(|t| t.subject == c.subject)),
            "explain context must place the subject in the calling workspace: {ctx:?}"
        );
        *self.explain_batches.lock().unwrap() += 1;
        Ok(ts
            .iter()
            .map(|t| {
                let call = Call {
                    filter: true,
                    object_type: t.object.split(':').next().unwrap_or_default().to_string(),
                    object: t.object.clone(),
                    relation: t.relation.clone(),
                };
                self.explained
                    .lock()
                    .unwrap()
                    .push((t.subject.clone(), call));
                self.grants(t)
            })
            .collect())
    }
    async fn refresh(
        &self,
        _account: Uuid,
        ts: &[RelationTuple],
        _ctx: &[RelationTuple],
    ) -> AppResult<bool> {
        self.refreshed.lock().unwrap().extend_from_slice(ts);
        Ok(true)
    }
    fn has_relation(&self, object_type: &str, relation: &str) -> bool {
        // The fake reads the same model file the real authorizer serves.
        let model: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../authz/model.json"
        )))
        .unwrap();
        model["type_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|td| td["type"] == object_type && td["relations"].get(relation).is_some())
    }
}

pub struct FakeVendor;

#[async_trait]
impl CredentialVendor for FakeVendor {
    async fn vend(&self, r: &CredentialRequest) -> AppResult<VendedCredential> {
        Ok(VendedCredential::Keys(StorageKeys {
            access_key_id: format!("AK-{:?}", r.access),
            secret_access_key: "secret".into(),
            session_token: "token".into(),
            expires_at: Utc::now() + Duration::minutes(60),
            endpoint: "http://storage.invalid".into(),
            region: "us-east-1".into(),
            path_style: true,
        }))
    }
}

#[derive(Default)]
pub struct MemFiles(pub Mutex<HashMap<String, Vec<u8>>>);

#[async_trait]
impl MetadataStore for MemFiles {
    async fn write(&self, _tenant: Tenant, location: &str, body: Vec<u8>) -> AppResult<()> {
        self.0.lock().unwrap().insert(location.to_string(), body);
        Ok(())
    }
    async fn read(&self, _tenant: Tenant, location: &str) -> AppResult<Vec<u8>> {
        self.0
            .lock()
            .unwrap()
            .get(location)
            .cloned()
            .ok_or_else(|| AppError::internal("missing"))
    }
}

pub struct FixedClock(pub Mutex<DateTime<Utc>>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

pub struct SeqIds(pub Mutex<u128>);

impl IdGenerator for SeqIds {
    fn new_id(&self) -> Uuid {
        let mut n = self.0.lock().unwrap();
        *n += 1;
        Uuid::from_u128(*n)
    }
}

/// The job queue over the shared in-memory state. Locks are a set of ids;
/// `LockWait::Wait` on a held row is a test bug, so it fails loudly.
pub struct MemQueue {
    mem: Arc<Mutex<Mem>>,
    locked: Arc<Mutex<HashSet<Uuid>>>,
}

impl MemQueue {
    pub fn new(mem: Arc<Mutex<Mem>>) -> Self {
        MemQueue {
            mem,
            locked: Arc::default(),
        }
    }
}

struct MemLock {
    id: Uuid,
    mem: Arc<Mutex<Mem>>,
    locked: Arc<Mutex<HashSet<Uuid>>>,
}

impl Drop for MemLock {
    fn drop(&mut self) {
        self.locked.lock().unwrap().remove(&self.id);
    }
}

#[async_trait]
impl JobLock for MemLock {
    async fn save(self: Box<Self>, job: &Job, effect: Option<Completion>) -> AppResult<()> {
        let mut mem = self.mem.lock().unwrap();
        if let Some(x) = mem.jobs.iter_mut().find(|x| x.id == job.id) {
            *x = job.clone();
        }
        let ws = job.workspace_id;
        let effect = match effect {
            Some(Completion::Served(s)) => Some(s),
            Some(other) => {
                apply_oltp(&mut mem, ws, other);
                None
            }
            None => None,
        };
        // Like the Postgres queue: only a record of the job's own workspace.
        if let Some(s) = effect
            && let Some(m) = mem
                .marts
                .iter_mut()
                .find(|m| m.id == s.mart_id && m.workspace_id == ws)
        {
            m.served_snapshot_id = Some(s.snapshot_id);
            m.refreshed_at = Some(Utc::now());
        }
        Ok(())
    }
}

/// The plane a workspace runs on in the fakes (the managed one unless set).
fn plane_of(mem: &Mem, workspace: Uuid) -> Uuid {
    mem.workspaces
        .iter()
        .find(|w| w.id == workspace)
        .and_then(|w| w.data_plane_id)
        .unwrap_or_else(crate::domain::data_plane::managed_plane_id)
}

#[async_trait]
impl JobQueue for MemQueue {
    async fn pending(
        &self,
        plane: Uuid,
        kinds: &[JobKind],
        limit: usize,
    ) -> AppResult<Vec<(Uuid, JobKind)>> {
        let mem = self.mem.lock().unwrap();
        Ok(mem
            .jobs
            .iter()
            .filter(|j| j.status == JobStatus::Pending && kinds.contains(&j.kind))
            .filter(|j| plane_of(&mem, j.workspace_id) == plane)
            .take(limit)
            .map(|j| (j.id, j.kind))
            .collect())
    }
    async fn placement(&self, id: Uuid) -> AppResult<Option<crate::ports::Placement>> {
        let mem = self.mem.lock().unwrap();
        Ok(mem
            .jobs
            .iter()
            .find(|j| j.id == id)
            .map(|j| crate::ports::Placement {
                account_id: lake_kernel::domain::Tenant::dev().account_id,
                account_active: true,
                account_closing: false,
                data_plane_id: Some(plane_of(&mem, j.workspace_id)),
            }))
    }
    async fn lock(&self, id: Uuid, wait: LockWait) -> AppResult<Option<(Job, Box<dyn JobLock>)>> {
        let Some(job) = self
            .mem
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|j| j.id == id)
            .cloned()
        else {
            return Ok(None);
        };
        if !self.locked.lock().unwrap().insert(id) {
            assert_eq!(
                wait,
                LockWait::Skip,
                "a waiting lock would deadlock the fake"
            );
            return Ok(None);
        }
        let lock = MemLock {
            id,
            mem: self.mem.clone(),
            locked: self.locked.clone(),
        };
        Ok(Some((job, Box::new(lock))))
    }
    async fn record_ai_usage(
        &self,
        agent: &str,
        id: Uuid,
        attempt: u32,
        usage: crate::domain::job_ai::AiUsage,
    ) -> AppResult<bool> {
        let mut mem = self.mem.lock().unwrap();
        let Some(j) = mem.jobs.iter_mut().find(|j| {
            j.id == id
                && j.status == JobStatus::Running
                && j.claimed_by.as_deref() == Some(agent)
                && (attempt == 0 || i64::from(attempt) == i64::from(j.attempt))
        }) else {
            return Ok(false);
        };
        j.ai_usage = Some(usage);
        Ok(true)
    }
    async fn renew(&self, agent: &str, ids: &[Uuid], until: DateTime<Utc>) -> AppResult<Vec<Uuid>> {
        let mut mem = self.mem.lock().unwrap();
        let mut out = Vec::new();
        for j in mem.jobs.iter_mut().filter(|j| ids.contains(&j.id)) {
            if j.status == JobStatus::Running && j.claimed_by.as_deref() == Some(agent) {
                j.lease_expires_at = Some(until);
                out.push(j.id);
            }
        }
        Ok(out)
    }
    async fn statuses(&self, ids: &[Uuid]) -> AppResult<Vec<(Uuid, JobStatus)>> {
        let mem = self.mem.lock().unwrap();
        Ok(mem
            .jobs
            .iter()
            .filter(|j| ids.contains(&j.id))
            .map(|j| (j.id, j.status))
            .collect())
    }
    async fn expired(&self, now: DateTime<Utc>) -> AppResult<Vec<Uuid>> {
        let mem = self.mem.lock().unwrap();
        Ok(mem
            .jobs
            .iter()
            .filter(|j| {
                j.status == JobStatus::Running && j.lease_expires_at.is_some_and(|t| t < now)
            })
            .map(|j| j.id)
            .collect())
    }
}

/// Unsigned tokens: base64url(JSON) with a fixed tag.
pub struct FakeTokens;

fn encode<C: serde::Serialize>(c: &C) -> String {
    format!(
        "{}.fake",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(c).unwrap())
    )
}

impl TokenSigner for FakeTokens {
    fn sign_access(&self, claims: &crate::domain::AccessTokenClaims) -> AppResult<String> {
        Ok(encode(claims))
    }
    fn verify_access(
        &self,
        token: &str,
        now: DateTime<Utc>,
    ) -> AppResult<crate::domain::AccessTokenClaims> {
        let body = token
            .strip_suffix(".fake")
            .ok_or_else(|| AppError::Unauthenticated("bad".into()))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| AppError::Unauthenticated("bad".into()))?;
        let claims: crate::domain::AccessTokenClaims =
            serde_json::from_slice(&bytes).map_err(|_| AppError::Unauthenticated("bad".into()))?;
        if !claims.is_access_token() || claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("expired".into()));
        }
        Ok(claims)
    }
    fn sign_job(&self, claims: &JobTokenClaims) -> AppResult<String> {
        Ok(encode(claims))
    }
    fn verify_job(&self, token: &str, now: DateTime<Utc>) -> AppResult<JobTokenClaims> {
        let body = token
            .strip_suffix(".fake")
            .ok_or_else(|| AppError::Unauthenticated("bad".into()))?;
        let claims: JobTokenClaims =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        if claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("expired".into()));
        }
        Ok(claims)
    }
    fn sign_data(&self, claims: &DataTokenClaims) -> AppResult<String> {
        Ok(encode(claims))
    }
    fn verify_data(&self, token: &str, now: DateTime<Utc>) -> AppResult<DataTokenClaims> {
        let body = token
            .strip_suffix(".fake")
            .ok_or_else(|| AppError::Unauthenticated("bad".into()))?;
        let claims: DataTokenClaims =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        if claims.exp <= now.timestamp() {
            return Err(AppError::Unauthenticated("expired".into()));
        }
        Ok(claims)
    }
}

/// OLTP completion effects on the in-memory records of workspace `ws`.
fn apply_oltp(mem: &mut Mem, ws: Uuid, effect: Completion) {
    match effect {
        Completion::Synced {
            synced_table_id,
            snapshot_id,
        } => {
            if let Some(t) = mem
                .synced
                .iter_mut()
                .find(|t| t.id == synced_table_id && t.workspace_id == ws)
            {
                t.synced_snapshot_id = Some(snapshot_id);
                t.synced_at = Some(Utc::now());
            }
        }
        Completion::Provisioned { instance_id } => {
            use crate::domain::InstanceState::{Available, Provisioning, Starting};
            if let Some(i) = mem
                .instances
                .iter_mut()
                .find(|i| i.id == instance_id && i.workspace_id == ws)
                .filter(|i| matches!(i.state, Provisioning | Starting))
            {
                i.state = Available;
            }
        }
        Completion::Stopped { instance_id } => {
            use crate::domain::InstanceState::{Stopped, Stopping};
            if let Some(i) = mem
                .instances
                .iter_mut()
                .find(|i| i.id == instance_id && i.workspace_id == ws && i.state == Stopping)
            {
                i.state = Stopped;
            }
        }
        Completion::FeedApplied {
            change_feed_id,
            lsn,
        } => {
            if let Some(f) = mem
                .feeds
                .iter_mut()
                .find(|f| f.id == change_feed_id && f.workspace_id == ws)
            {
                f.applied_lsn = Some(lsn);
            }
        }
        Completion::SystemExported {
            table, to_cursor, ..
        } => super::system::exported(mem, table, to_cursor),
        Completion::VectorSynced {
            index_id,
            snapshot_id,
            indexed_rows,
        } => super::ai::synced(mem, (ws, index_id), snapshot_id, indexed_rows),
        Completion::Served(_) => {}
    }
}

/// A fixed list of connected agents.
#[derive(Default)]
pub struct FakeAgents(pub Mutex<Vec<crate::domain::ConnectedAgent>>);

impl AgentDirectory for FakeAgents {
    fn connected(&self) -> Vec<crate::domain::ConnectedAgent> {
        self.0.lock().unwrap().clone()
    }
}
