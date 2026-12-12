//! StatementService and CredentialService against in-memory fakes.

use super::credentials::CredentialService;
use super::gate::TokenGate;
use super::query::QueryError;
use super::statements::{Clock, ExecuteRequest, StatementDeps, StatementService};
use crate::domain::credentials::{Access, MAX_TTL_SECS};
use crate::domain::statements::{HistoryEntry, Rows, StatementRecord, Status};
use crate::domain::token::sign_for_tests;
use crate::ports::warehouse::*;
use crate::ports::{Authorizer, AuthzError, StoreRef};
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

const KEY: &[u8] = b"statement-test-key";

/// Relations held: (principal, relation, object).
#[derive(Default)]
struct Fga(Mutex<BTreeSet<(Uuid, String, String)>>);

impl Fga {
    fn grant(&self, who: Uuid, relation: &str, object: &str) {
        self.0
            .lock()
            .unwrap()
            .insert((who, relation.into(), object.into()));
    }
}

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        (p, _): (Uuid, Uuid),
        relation: &str,
        object: &str,
    ) -> Result<bool, AuthzError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .contains(&(p, relation.into(), object.into())))
    }
}

/// The control plane: a warehouse in `state`, turning running when asked again.
struct Control {
    warehouse: Uuid,
    state: Mutex<String>,
    sessions: Mutex<u32>,
    instance: Mutex<DatabaseSession>,
    history: Mutex<Vec<HistoryEntry>>,
}

#[async_trait::async_trait]
impl ControlPlane for Control {
    async fn warehouse_session(
        &self,
        _: &str,
        id: Uuid,
        _: Uuid,
    ) -> Result<WarehouseSession, ControlError> {
        *self.sessions.lock().unwrap() += 1;
        if id != self.warehouse {
            return Err(ControlError::NotFound(
                "NOT_FOUND: no such warehouse".into(),
            ));
        }
        let state = {
            let mut s = self.state.lock().unwrap();
            let now = s.clone();
            if now == "starting" {
                *s = "running".into();
            }
            now
        };
        Ok(WarehouseSession {
            principal: "alice".into(),
            catalog_token: "job:catalog-token".into(),
            warehouse: Warehouse {
                id,
                name: "wh".into(),
                kind: "sql_warehouse".into(),
                engine: "duckdb".into(),
                state,
                threads: Some(2),
                memory_gb: Some(4),
            },
        })
    }
    async fn database_session(&self, _: &str, name: &str) -> Result<DatabaseSession, ControlError> {
        let s = self.instance.lock().unwrap().clone();
        if name != "app" {
            return Err(ControlError::NotFound("NOT_FOUND".into()));
        }
        Ok(s)
    }
    async fn report_history(&self, entries: &[HistoryEntry]) -> Result<(), ControlError> {
        self.history.lock().unwrap().extend_from_slice(entries);
        Ok(())
    }
}

/// Returns one row; `SELECT 'slow'` waits until cancelled.
#[derive(Default)]
struct Engine(Mutex<Vec<EngineRun>>);

#[async_trait::async_trait]
impl WarehouseEngine for Engine {
    async fn run(&self, run: EngineRun, cancel: Cancel) -> Result<EngineOutput, EngineFailure> {
        self.0.lock().unwrap().push(run.clone());
        if run.sql.contains("'slow'") {
            cancel.cancelled().await;
            return Err(EngineFailure::Cancelled);
        }
        if run.sql.contains("secret") {
            // What DuckDB says when the catalog refuses the ATTACH.
            return Err(EngineFailure::PermissionDenied(
                "IO Error: HTTP GET error on 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg/v1/config?warehouse=demo' (HTTP 403 Forbidden_403)".into(),
            ));
        }
        if run.sql.contains("amout") {
            return Err(EngineFailure::Query(
                "Binder Error: column \"amout\" not found; storage s3://lake/managed/x at 10.1.2.3:9000".into(),
            ));
        }
        let rows = Rows {
            columns: vec![("n".into(), "BIGINT".into())],
            rows: vec![vec![json!(1)]],
            truncated: false,
        };
        let profile = json!({"children": [{"operator_name": "PROJECTION", "operator_cardinality": "1", "operator_timing": "0.002", "children": []}]});
        Ok(EngineOutput {
            rows,
            profile: Some(profile),
        })
    }
}

#[derive(Default)]
struct Log(Mutex<HashMap<Uuid, StatementRecord>>);

#[async_trait::async_trait]
impl StatementLog for Log {
    async fn append(&self, r: &StatementRecord) -> Result<(), String> {
        self.0.lock().unwrap().insert(r.id, r.clone());
        Ok(())
    }
    async fn find(&self, id: Uuid) -> Result<Option<StatementRecord>, String> {
        Ok(self.0.lock().unwrap().get(&id).cloned())
    }
}

#[derive(Default)]
struct Issuer(Mutex<Vec<LoginRequest>>);

#[async_trait::async_trait]
impl LoginIssuer for Issuer {
    fn endpoint(&self) -> Result<(String, u16), IssueError> {
        Ok(("oltp.internal".into(), 5443))
    }
    async fn issue(&self, r: &LoginRequest) -> Result<(), IssueError> {
        self.0.lock().unwrap().push(r.clone());
        Ok(())
    }
}

struct Fixture {
    service: StatementService,
    credentials: CredentialService,
    fga: Arc<Fga>,
    control: Arc<Control>,
    engine: Arc<Engine>,
    log: Arc<Log>,
    issuer: Arc<Issuer>,
    ws: Uuid,
    wh: Uuid,
    alice: Uuid,
    bob: Uuid,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn fixture() -> Fixture {
    let (ws, wh, alice, bob) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let fga = Arc::new(Fga::default());
    fga.grant(alice, "can_use", &format!("compute:{wh}"));
    fga.grant(bob, "can_use", &format!("compute:{wh}"));
    let instance = DatabaseSession {
        principal: "alice".into(),
        instance_id: Uuid::new_v4(),
        database: format!("db_{}", Uuid::new_v4().simple()),
        state: "AVAILABLE".into(),
        capacity: "CU_2".into(),
    };
    let control = Arc::new(Control {
        warehouse: wh,
        state: Mutex::new("running".into()),
        sessions: Mutex::new(0),
        instance: Mutex::new(instance),
        history: Mutex::new(vec![]),
    });
    let (engine, log, issuer) = (
        Arc::new(Engine::default()),
        Arc::new(Log::default()),
        Arc::new(Issuer::default()),
    );
    let clock: Clock = Arc::new(now_ms);
    let gate = TokenGate::new(KEY.to_vec()).with_bootstrap_account(true);
    let service = StatementService::new(StatementDeps {
        gate: gate.clone(),
        authorizer: fga.clone(),
        control: control.clone(),
        engine: engine.clone(),
        log: log.clone(),
        clock: clock.clone(),
        ttl: Duration::from_secs(60),
    });
    let credentials =
        CredentialService::new(gate, fga.clone(), control.clone(), issuer.clone(), clock);
    Fixture {
        service,
        credentials,
        fga,
        control,
        engine,
        log,
        issuer,
        ws,
        wh,
        alice,
        bob,
    }
}

impl Fixture {
    fn token(&self, who: Uuid) -> String {
        let exp = now_ms() / 1000 + 600;
        sign_for_tests(
            KEY,
            &json!({"sub": who, "ws": self.ws, "exp": exp, "typ": "data", "aud": "lake-query-gateway"}),
        )
    }

    fn request(&self, who: Uuid, sql: &str, wait: u32) -> ExecuteRequest {
        ExecuteRequest {
            token: self.token(who),
            warehouse_id: self.wh,
            statement: sql.into(),
            catalog: Some("main".into()),
            schema: Some("sales".into()),
            parameters: vec![],
            row_limit: None,
            wait_seconds: Some(wait),
        }
    }

    async fn settle(&self, id: Uuid) -> StatementRecord {
        for _ in 0..200 {
            let r = self.service.get(&self.token(self.alice), id).await.unwrap();
            if r.status.is_terminal() {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("statement {id} did not finish");
    }
}

// covers("AC-WH-01")
#[tokio::test]
async fn a_select_runs_as_the_caller_and_records_m1_and_m2() {
    let f = fixture();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT n FROM orders", 5))
        .await
        .unwrap();
    assert_eq!(r.status, Status::Succeeded);
    assert_eq!(r.result.as_ref().unwrap().rows, vec![vec![json!(1)]]);
    assert_eq!(r.tables, vec!["main.sales.orders".to_string()]);
    let run = f.engine.0.lock().unwrap()[0].clone();
    assert_eq!(
        run.catalog_token, "job:catalog-token",
        "the catalog decides per table, as the caller"
    );
    assert_eq!(run.catalogs, vec!["main".to_string()]);
    assert_eq!(
        (run.threads, run.memory_gb, run.row_limit),
        (Some(2), Some(4), 10_000)
    );
    let logged = f.log.0.lock().unwrap().get(&r.id).cloned().unwrap();
    assert_eq!(logged.text, "SELECT n FROM orders");
    assert!(
        logged.result.is_none(),
        "rows never reach the statement log"
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    let history = f.control.history.lock().unwrap().clone();
    let last = history.iter().rfind(|e| e.statement_id == r.id).unwrap();
    assert_eq!(last.status, "succeeded");
    let sent = serde_json::to_string(&history).unwrap();
    assert!(
        !sent.contains("SELECT n FROM") && !sent.contains("PROJECTION"),
        "M1 only: {sent}"
    );
}

// covers("AC-WH-01")
#[tokio::test]
async fn a_table_the_catalog_refuses_fails_the_statement() {
    let f = fixture();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT * FROM secret", 5))
        .await
        .unwrap();
    assert_eq!(r.status, Status::Failed);
    let error = r.error.unwrap();
    assert_eq!(error.error_code, "PERMISSION_DENIED");
    // business-spec copy.permission_denied_select; no engine text.
    assert_eq!(
        error.message,
        "PERMISSION_DENIED: you do not have SELECT on this table."
    );
    assert!(r.result.is_none());
    let logged = f.log.find(r.id).await.unwrap().unwrap();
    let text = format!("{:?}", logged.error);
    for leak in ["127.0.0.1", "iceberg", "Forbidden", "IO Error"] {
        assert!(!text.contains(leak), "{text}");
    }
}

#[tokio::test]
async fn a_statement_mistake_keeps_its_explanation_without_addresses() {
    let f = fixture();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT amout FROM main.s.t", 5))
        .await
        .unwrap();
    assert_eq!(r.status, Status::Failed);
    let error = r.error.unwrap();
    assert_eq!(error.error_code, "INVALID_PARAMETER_VALUE");
    assert!(error.message.contains("column \"amout\" not found"));
    for leak in ["s3://", "10.1.2.3", "lake/managed"] {
        assert!(!error.message.contains(leak), "{}", error.message);
    }
}

#[tokio::test]
async fn writes_and_bad_limits_are_refused_before_anything_runs() {
    let f = fixture();
    for sql in [
        "INSERT INTO t VALUES (1)",
        "DROP TABLE t",
        "COPY t TO 'x'",
        "SELECT 1; SELECT 2",
    ] {
        let e = f
            .service
            .execute(f.request(f.alice, sql, 0))
            .await
            .unwrap_err();
        assert!(matches!(e, QueryError::Invalid(_)), "{sql}: {e:?}");
    }
    let mut req = f.request(f.alice, "SELECT 1", 0);
    req.row_limit = Some(100_001);
    assert!(matches!(
        f.service.execute(req).await,
        Err(QueryError::Invalid(_))
    ));
    let mut req = f.request(f.alice, "SELECT 1", 0);
    req.wait_seconds = Some(51);
    assert!(matches!(
        f.service.execute(req).await,
        Err(QueryError::Invalid(_))
    ));
    assert_eq!(*f.control.sessions.lock().unwrap(), 0);
    assert!(f.engine.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_can_use_nothing_reaches_the_control_plane() {
    let f = fixture();
    let carol = Uuid::new_v4();
    let e = f
        .service
        .execute(f.request(carol, "SELECT 1", 0))
        .await
        .unwrap_err();
    assert!(matches!(e, QueryError::PermissionDenied(_)));
    assert_eq!(*f.control.sessions.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_stopped_warehouse_is_started_and_the_statement_waits_pending() {
    let f = fixture();
    *f.control.state.lock().unwrap() = "starting".into();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT 1", 0))
        .await
        .unwrap();
    assert_eq!(r.status, Status::Pending);
    let done = f.settle(r.id).await;
    assert_eq!(done.status, Status::Succeeded);
    assert!(
        *f.control.sessions.lock().unwrap() >= 2,
        "asked again until running"
    );
}

#[tokio::test]
async fn others_need_can_monitor_to_read_and_can_manage_to_cancel() {
    let f = fixture();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT 'slow'", 0))
        .await
        .unwrap();
    let bob = f.token(f.bob);
    assert!(matches!(
        f.service.get(&bob, r.id).await,
        Err(QueryError::PermissionDenied(_))
    ));
    assert!(matches!(
        f.service.profile(&bob, r.id).await,
        Err(QueryError::PermissionDenied(_))
    ));
    assert!(matches!(
        f.service.cancel(&bob, r.id).await,
        Err(QueryError::PermissionDenied(_))
    ));
    f.fga
        .grant(f.bob, "can_monitor", &format!("compute:{}", f.wh));
    assert!(f.service.get(&bob, r.id).await.is_ok());
    f.fga
        .grant(f.bob, "can_manage", &format!("compute:{}", f.wh));
    let cancelled = f.service.cancel(&bob, r.id).await.unwrap();
    assert_eq!(cancelled.status, Status::Cancelled);
    assert_eq!(
        f.settle(r.id).await.status,
        Status::Cancelled,
        "terminal states are final"
    );
    let other_ws = sign_for_tests(
        KEY,
        &json!({"sub": f.alice, "ws": Uuid::new_v4(), "exp": now_ms() / 1000 + 600, "typ": "data", "aud": "lake-query-gateway"}),
    );
    assert!(matches!(
        f.service.get(&other_ws, r.id).await,
        Err(QueryError::NotFound(_))
    ));
}

#[tokio::test]
async fn the_profile_comes_from_the_log_once_memory_forgot_it() {
    let f = fixture();
    let r = f
        .service
        .execute(f.request(f.alice, "SELECT n FROM orders", 5))
        .await
        .unwrap();
    let mut logged = f.log.0.lock().unwrap().get(&r.id).cloned().unwrap();
    logged.id = Uuid::new_v4();
    f.log.0.lock().unwrap().insert(logged.id, logged.clone());
    let p = f
        .service
        .profile(&f.token(f.alice), logged.id)
        .await
        .unwrap();
    assert_eq!(p.statement, "SELECT n FROM orders");
    assert_eq!(p.operators[0].name, "PROJECTION");
    assert_eq!(p.operators[0].rows, 1);
}

#[tokio::test]
async fn credentials_follow_the_acl_level_and_last_an_hour_at_most() {
    let f = fixture();
    let instance = f.control.instance.lock().unwrap().instance_id;
    let object = format!("database_instance:{instance}");
    let token = f.token(f.alice);
    assert!(matches!(
        f.credentials.issue(&token, "app").await,
        Err(QueryError::PermissionDenied(_))
    ));
    f.fga.grant(f.alice, "can_use", &object);
    let c = f.credentials.issue(&token, "app").await.unwrap();
    assert_eq!((c.host.as_str(), c.port), ("oltp.internal", 5443));
    let ttl_ms = c.expires_at - now_ms();
    assert!(ttl_ms > 0 && ttl_ms <= MAX_TTL_SECS * 1000, "{ttl_ms} ms");
    let issued = f.issuer.0.lock().unwrap().clone();
    assert_eq!(c.expires_at, issued[0].valid_until * 1000, "epoch ms");
    assert_eq!(issued[0].access, Access::Read);
    assert_eq!(issued[0].database_connection_limit, 50, "CU_2");
    assert_eq!(c.username, issued[0].role);
    f.fga.grant(f.alice, "can_manage", &object);
    f.credentials.issue(&token, "app").await.unwrap();
    assert_eq!(f.issuer.0.lock().unwrap()[1].access, Access::ReadWrite);
    f.control.instance.lock().unwrap().state = "STOPPED".into();
    assert!(matches!(
        f.credentials.issue(&token, "app").await,
        Err(QueryError::FailedPrecondition(_))
    ));
}
