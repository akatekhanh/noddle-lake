//! The account purge (ADR-039) over an in-memory world: order, shared
//! stores, resuming after a failure, waiting on OLTP drops, verification
//! and the fixture path's refusals.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::fakes::MemPlatform;
use crate::application::platform::purge::{PurgeDeps, PurgePorts, PurgeService, PurgeSettings};
use crate::domain::platform_ops::lifecycle::{Closure, ClosureState};
use crate::domain::platform_ops::purge::{PurgeRun, PurgeStep};
use crate::domain::platform_ops::purge_plan::{ForeignKey, OnDelete, PurgePlan, TenantTable};
use crate::ports::StaffRecords;
use crate::ports::purge::*;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::{Clock, IdGenerator};

const STORE: &str = "01OWNSTORE";

pub(super) struct World {
    tables: Vec<TenantTable>,
    account: PurgeAccount,
    store_users: i64,
    holdings: Holdings,
    rows: BTreeMap<String, i64>,
    retained: i64,
    frozen: u32,
    deleted_order: Vec<String>,
    tombstoned: bool,
    /// A table whose rows survive one delete (a writer racing the purge).
    stubborn: Option<String>,
    tuples: BTreeMap<String, Vec<Uuid>>,
    authz_failures: u32,
    store_deleted: bool,
    prefixes_deleted: Vec<String>,
    jobs: BTreeMap<Uuid, String>,
    pub(super) run: Option<PurgeRun>,
    pub(super) workspace_requests: Vec<WorkspacePurge>,
    /// What the data plane answers, one per request; Unavailable after.
    pub(super) reaches: Vec<PlaneReach>,
}

#[derive(Clone)]
pub(super) struct Fake(Arc<Mutex<World>>);

fn table(name: &str) -> TenantTable {
    TenantTable {
        name: name.into(),
        has_account_id: true,
        has_workspace_id: name != "workspaces",
        purger_covered: true,
    }
}

fn keys() -> Vec<ForeignKey> {
    let key = |child: &str, parent: &str| ForeignKey {
        child: child.into(),
        columns: vec![format!("{parent}_id")],
        parent: parent.into(),
        nullable: false,
        on_delete: OnDelete::Blocks,
    };
    vec![key("catalogs", "workspaces"), key("jobs", "workspaces")]
}

impl Fake {
    fn new(id: Uuid) -> Self {
        let ws = Uuid::from_u128(7);
        let catalog = Uuid::from_u128(8);
        let names = [
            "workspaces",
            "catalogs",
            "jobs",
            "secret_namespace_deletions",
        ];
        World {
            tables: names.into_iter().map(table).collect(),
            account: PurgeAccount {
                id,
                name: "pc-desktop-abc123".into(),
                mode: "saas".into(),
                status: "closing".into(),
                fga_store: Some(STORE.into()),
            },
            store_users: 0,
            holdings: Holdings {
                workspaces: vec![ws],
                instances: Vec::new(),
                storage: vec![
                    format!("s3://lake/metastore/{catalog}/"),
                    "s3://elsewhere/x/".into(),
                ],
                external: vec!["s3://customer/data/".into()],
            },
            rows: BTreeMap::from([
                ("workspaces".into(), 2),
                ("catalogs".into(), 3),
                ("jobs".into(), 4),
            ]),
            retained: 1,
            frozen: 0,
            deleted_order: Vec::new(),
            tombstoned: false,
            stubborn: None,
            tuples: BTreeMap::from([(STORE.to_string(), vec![id, catalog, Uuid::from_u128(99)])]),
            authz_failures: 0,
            store_deleted: false,
            prefixes_deleted: Vec::new(),
            jobs: BTreeMap::new(),
            run: None,
            workspace_requests: Vec::new(),
            reaches: Vec::new(),
        }
        .into()
    }

    pub(super) fn w(&self) -> std::sync::MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }
}

impl From<World> for Fake {
    fn from(w: World) -> Self {
        Fake(Arc::new(Mutex::new(w)))
    }
}

#[async_trait]
impl TenantRecords for Fake {
    async fn schema(&self) -> AppResult<(Vec<TenantTable>, Vec<ForeignKey>)> {
        Ok((self.w().tables.clone(), keys()))
    }
    async fn account(&self, id: Uuid) -> AppResult<Option<PurgeAccount>> {
        let w = self.w();
        Ok((w.account.id == id).then(|| w.account.clone()))
    }
    async fn store_users(&self, _store: &str, _except: Uuid) -> AppResult<i64> {
        Ok(self.w().store_users)
    }
    async fn holdings(&self, _account: Uuid) -> AppResult<Holdings> {
        Ok(self.w().holdings.clone())
    }
    async fn object_ids(&self, _account: Uuid) -> AppResult<BTreeSet<Uuid>> {
        Ok(BTreeSet::from([Uuid::from_u128(7), Uuid::from_u128(8)]))
    }
    async fn counts(&self, _account: Uuid, tables: &[String]) -> AppResult<BTreeMap<String, i64>> {
        let w = self.w();
        Ok(tables
            .iter()
            .map(|t| {
                let n = match t.as_str() {
                    "secret_namespace_deletions" => w.retained,
                    _ => w.rows.get(t).copied().unwrap_or(0),
                };
                (t.clone(), n)
            })
            .collect())
    }
    async fn freeze(&self, _account: Uuid) -> AppResult<()> {
        self.w().frozen += 1;
        Ok(())
    }
    async fn shred_tombstone(&self, _account: Uuid) -> AppResult<i64> {
        self.w().retained += 1;
        Ok(42)
    }
    async fn job_states(&self, _account: Uuid, jobs: &[Uuid]) -> AppResult<Vec<(Uuid, String)>> {
        let w = self.w();
        Ok(jobs
            .iter()
            .filter_map(|j| w.jobs.get(j).map(|s| (*j, s.clone())))
            .collect())
    }
    async fn delete(&self, _account: Uuid, plan: &PurgePlan) -> AppResult<BTreeMap<String, u64>> {
        let mut w = self.w();
        let mut deleted = BTreeMap::new();
        for t in &plan.order {
            w.deleted_order.push(t.clone());
            if w.stubborn.as_deref() == Some(t.as_str()) {
                w.stubborn = None;
                continue;
            }
            let n = w.rows.insert(t.clone(), 0).unwrap_or(0);
            deleted.insert(t.clone(), u64::try_from(n).unwrap());
        }
        Ok(deleted)
    }
    async fn tombstone(&self, _account: Uuid) -> AppResult<()> {
        self.w().tombstoned = true;
        Ok(())
    }
}

#[async_trait]
impl PurgeJournal for Fake {
    async fn run(&self, _account: Uuid) -> AppResult<Option<PurgeRun>> {
        Ok(self.w().run.clone())
    }
    async fn save(&self, run: &PurgeRun) -> AppResult<()> {
        self.w().run = Some(run.clone());
        Ok(())
    }
    async fn claim(&self, _a: Uuid, _h: Uuid, _u: DateTime<Utc>) -> AppResult<bool> {
        Ok(true)
    }
    async fn release(&self, _a: Uuid, _h: Uuid) -> AppResult<()> {
        Ok(())
    }
}

#[async_trait]
impl AuthzPurge for Fake {
    async fn bootstrap_store(&self) -> AppResult<Option<String>> {
        Ok(Some("01BOOTSTRAP".into()))
    }
    async fn delete_tuples_of(&self, store: &str, ids: &BTreeSet<Uuid>) -> AppResult<u64> {
        let mut w = self.w();
        let tuples = w.tuples.get_mut(store).unwrap();
        let before = tuples.len();
        tuples.retain(|t| !ids.contains(t));
        Ok(u64::try_from(before - tuples.len()).unwrap())
    }
    async fn delete_store(&self, store: &str) -> AppResult<u64> {
        let mut w = self.w();
        if w.authz_failures > 0 {
            w.authz_failures -= 1;
            return Err(AppError::unavailable("OpenFGA is down"));
        }
        w.store_deleted = true;
        Ok(w.tuples.remove(store).map_or(0, |t| t.len() as u64))
    }
}

#[async_trait]
impl StoragePurge for Fake {
    async fn delete_prefix(&self, prefix: &str) -> AppResult<u64> {
        self.w().prefixes_deleted.push(prefix.into());
        Ok(5)
    }
}

#[async_trait]
impl DataPlanePurge for Fake {
    async fn purge_workspace(&self, request: &WorkspacePurge) -> AppResult<PlaneReach> {
        let mut w = self.w();
        w.workspace_requests.push(request.clone());
        Ok(match w.reaches.is_empty() {
            true => PlaneReach::Unavailable("no channel".into()),
            false => w.reaches.remove(0),
        })
    }
}

#[async_trait]
impl OltpDrops for Fake {
    async fn queue_drop(&self, _account: Uuid, instance: &PurgeInstance) -> AppResult<Uuid> {
        let job = Uuid::from_u128(instance.id.as_u128() + 1000);
        self.w().jobs.insert(job, "pending".into());
        Ok(job)
    }
}

struct Now(Mutex<DateTime<Utc>>);
impl Clock for Now {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}
struct Ids(Mutex<u128>);
impl IdGenerator for Ids {
    fn new_id(&self) -> Uuid {
        let mut n = self.0.lock().unwrap();
        *n += 1;
        Uuid::from_u128(1 << 64 | *n)
    }
}

pub(super) struct Setup {
    pub(super) fake: Fake,
    staff: Arc<MemPlatform>,
    clock: Arc<Now>,
    pub(super) purge: PurgeService,
    id: Uuid,
}

pub(super) fn setup(dev_auth: bool) -> Setup {
    let id = Uuid::from_u128(1);
    let fake = Fake::new(id);
    let staff = Arc::new(MemPlatform::default());
    let clock = Arc::new(Now(Mutex::new(Utc::now())));
    let purge = PurgeService::new(PurgeDeps {
        ports: PurgePorts {
            records: Arc::new(fake.clone()),
            journal: Arc::new(fake.clone()),
            authz: Arc::new(fake.clone()),
            storage: Some(Arc::new(fake.clone())),
            workspaces: Arc::new(fake.clone()),
        },
        staff: staff.clone(),
        oltp: Some(Arc::new(fake.clone())),
        clock: clock.clone(),
        ids: Arc::new(Ids(Mutex::new(0))),
        settings: PurgeSettings {
            bucket: "lake".into(),
            bootstrap_account: Uuid::from_u128(2),
            dev_auth,
            data_plane_wait_days: 7,
        },
    });
    Setup {
        fake,
        staff,
        clock,
        purge,
        id,
    }
}

/// A confirmed closure whose export window ended.
pub(super) async fn due_closure(s: &Setup) {
    let past = s.clock.now() - Duration::days(40);
    let mut closure = Closure::request(None, s.id, "admin", "", past).unwrap();
    closure.confirm("root", past).unwrap();
    s.staff.save_closure(&closure).await.unwrap();
}

async fn closure_state(s: &Setup) -> ClosureState {
    s.staff.closure(s.id).await.unwrap().unwrap().state
}

#[tokio::test]
async fn a_due_closure_is_purged_in_key_order_verified_and_reported() {
    let s = setup(false);
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 1);
    assert_eq!(closure_state(&s).await, ClosureState::Deleted);
    {
        let w = s.fake.w();
        // Children before the parent they reference; the retained table never.
        assert_eq!(w.deleted_order, ["catalogs", "jobs", "workspaces"]);
        assert!(w.tombstoned && w.store_deleted && w.frozen == 1);
        let catalog = Uuid::from_u128(8);
        assert_eq!(
            w.prefixes_deleted,
            [
                format!("s3://lake/accounts/{}/", s.id),
                format!("s3://lake/metastore/{catalog}/"),
                format!("s3://lake/oltp-backups/{}/", Uuid::from_u128(7)),
            ]
        );
        let run = w.run.clone().unwrap();
        assert_eq!(run.step, PurgeStep::Done);
        assert_eq!(run.report.before["jobs"], 4);
        assert!(run.report.after.values().all(|n| *n == 0));
        assert_eq!(run.report.retained["secret_namespace_deletions"], 2);
        assert_eq!(run.report.data_plane.shred_tombstone, Some(42));
        assert_eq!(run.report.data_plane.storage.objects_removed, 15);
        assert!(
            run.report
                .data_plane
                .storage
                .left
                .iter()
                .any(|l| l.starts_with("s3://elsewhere/x/"))
        );
        assert!(
            run.report
                .data_plane
                .left
                .iter()
                .any(|l| l.starts_with("serving: ws_"))
        );
    }
    let audit = s.staff.actions(Some(s.id), None, None, 10).await.unwrap();
    let (_, entry) = audit
        .iter()
        .find(|(_, a)| a.action == "purgeAccount")
        .unwrap();
    assert_eq!(
        entry.after.as_ref().unwrap()["report"]["before"]["catalogs"],
        3
    );
    assert_eq!(
        entry.after.as_ref().unwrap()["report"]["after"]["catalogs"],
        0
    );
}

#[tokio::test]
async fn a_shared_store_loses_only_the_accounts_tuples() {
    let s = setup(false);
    s.fake.w().store_users = 1;
    due_closure(&s).await;
    s.purge.run_due().await.unwrap();
    let w = s.fake.w();
    assert!(!w.store_deleted);
    assert_eq!(
        w.tuples[STORE],
        [Uuid::from_u128(99)],
        "the other account's tuple stays"
    );
    let authz = &w.run.as_ref().unwrap().report.authz;
    assert!(authz.shared && authz.tuples_deleted == 2);
}

#[tokio::test]
async fn a_failed_step_is_recorded_and_the_next_pass_resumes_there() {
    let s = setup(false);
    s.fake.w().authz_failures = 1;
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 0);
    let run = s.fake.w().run.clone().unwrap();
    assert_eq!(run.step, PurgeStep::Authz);
    assert!(run.last_error.unwrap().contains("OpenFGA"));
    assert_eq!(closure_state(&s).await, ClosureState::Confirmed);
    assert_eq!(s.purge.run_due().await.unwrap(), 1);
    let w = s.fake.w();
    assert_eq!(w.frozen, 1, "steps already done are not repeated");
    assert_eq!(w.prefixes_deleted.len(), 3);
    assert!(w.run.as_ref().unwrap().last_error.is_none());
}

#[tokio::test]
async fn oltp_drops_are_waited_for_then_reported_when_a_plane_never_runs_them() {
    let s = setup(false);
    let instance = PurgeInstance {
        id: Uuid::from_u128(5),
        workspace_id: Uuid::from_u128(7),
        database: "db_5".into(),
    };
    s.fake.w().holdings.instances = vec![instance];
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 0, "waits on the drop job");
    assert_eq!(s.fake.w().run.as_ref().unwrap().step, PurgeStep::DataPlane);
    assert_eq!(s.purge.run_due().await.unwrap(), 0);
    assert_eq!(s.fake.w().jobs.len(), 1, "queued once");
    *s.clock.0.lock().unwrap() += Duration::days(8);
    assert_eq!(s.purge.run_due().await.unwrap(), 1);
    let left = s.fake.w().run.clone().unwrap().report.data_plane.left;
    assert!(
        left.iter().any(|l| l.starts_with("oltp: drop job")),
        "{left:?}"
    );
}

#[tokio::test]
async fn rows_left_at_verification_send_the_run_back_to_the_records_step() {
    let s = setup(false);
    s.fake.w().stubborn = Some("jobs".into());
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 0);
    let run = s.fake.w().run.clone().unwrap();
    assert_eq!(run.step, PurgeStep::Records);
    assert!(run.last_error.unwrap().contains("rows left"));
    assert!(!s.fake.w().tombstoned);
    assert_eq!(s.purge.run_due().await.unwrap(), 1);
    assert!(s.fake.w().tombstoned);
}

#[tokio::test]
async fn a_table_the_purger_cannot_reach_stops_it_before_anything_is_deleted() {
    let s = setup(false);
    s.fake.w().tables[1].purger_covered = false;
    due_closure(&s).await;
    assert_eq!(s.purge.run_due().await.unwrap(), 0);
    let w = s.fake.w();
    assert_eq!(w.frozen, 0);
    assert!(w.deleted_order.is_empty() && w.prefixes_deleted.is_empty());
    assert!(
        w.run
            .as_ref()
            .unwrap()
            .last_error
            .as_ref()
            .unwrap()
            .contains("catalogs")
    );
}

#[tokio::test]
async fn fixture_purges_need_dev_auth_a_fixture_name_and_never_take_the_bootstrap() {
    let s = setup(false);
    let err = s.purge.purge_fixture(s.id).await.unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
    let s = setup(true);
    s.fake.w().account.name = "acme".into();
    let err = s.purge.purge_fixture(s.id).await.unwrap_err();
    assert!(matches!(err, AppError::FailedPrecondition(_)), "{err:?}");
    s.fake.w().account.name = "review-outbox-0123456789".into();
    let run = s.purge.purge_fixture(s.id).await.unwrap();
    assert_eq!(run.step, PurgeStep::Done);
    assert_eq!(
        closure_state_or_none(&s).await,
        None,
        "no closure is involved"
    );
    s.fake.w().account.id = Uuid::from_u128(2);
    let err = s.purge.purge_fixture(Uuid::from_u128(2)).await.unwrap_err();
    assert!(err.to_string().contains("bootstrap"), "{err}");
}

async fn closure_state_or_none(s: &Setup) -> Option<ClosureState> {
    s.staff.closure(s.id).await.unwrap().map(|c| c.state)
}
