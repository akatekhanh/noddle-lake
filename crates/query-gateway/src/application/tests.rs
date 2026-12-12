//! QueryService against in-memory fakes.

use super::query::{NO_ACCOUNT, NO_SELECT, OTHER_ACCOUNT, QueryError, QueryRequest, QueryService};
use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::domain::token::sign_for_tests;
use crate::ports::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const KEY: &[u8] = b"k";
/// The fixture account's OpenFGA store.
const STORE: &str = "01JACCOUNTASTORE";
/// How the fake records a check in the bootstrap account's store.
const BOOTSTRAP: &str = "bootstrap";

/// One OpenFGA store per account: members per store.
#[derive(Default)]
struct Fga {
    members: BTreeMap<String, Vec<Uuid>>,
    asked: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, store: StoreRef<'_>, p: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        let store = match store {
            StoreRef::Id(id) => id,
            StoreRef::Bootstrap => BOOTSTRAP,
        };
        self.asked.lock().unwrap().push(store.to_string());
        Ok(self.members.get(store).is_some_and(|m| m.contains(&p)))
    }

    async fn holds(
        &self,
        _: StoreRef<'_>,
        _: (Uuid, Uuid),
        _: &str,
        _: &str,
    ) -> Result<bool, AuthzError> {
        Ok(false)
    }
}

/// resolvePolicies: SELECT on `selectable`, and a row filter and mask on
/// any table in `governed`.
#[derive(Default)]
struct Policies {
    selectable: Vec<Uuid>,
    governed: Mutex<Vec<Uuid>>,
    asked: Mutex<Vec<Vec<Uuid>>>,
}

#[async_trait::async_trait]
impl PolicySource for Policies {
    async fn resolve(&self, _: &str, ids: &[Uuid]) -> Result<Vec<ResolvedTable>, PolicyError> {
        self.asked.lock().unwrap().push(ids.to_vec());
        let governed = self.governed.lock().unwrap();
        Ok(ids
            .iter()
            .map(|id| {
                let select = self.selectable.contains(id);
                let policy = select && governed.contains(id);
                let filter = json!({"op": "compare", "cmp": ">", "left": {"op": "column", "name": "n"}, "right": {"op": "number", "value": "1"}});
                ResolvedTable {
                    table_id: *id,
                    select,
                    row_filter: policy.then(|| serde_json::from_value(filter).unwrap()),
                    column_masks: if policy {
                        BTreeMap::from([("n".into(), serde_json::from_value(json!({"op": "null"})).unwrap())])
                    } else {
                        BTreeMap::new()
                    },
                }
            })
            .collect())
    }
}

#[derive(Default)]
struct Engine {
    marts: BTreeMap<String, MartSource>,
    ran: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl ServingEngine for Engine {
    async fn mart_sources(
        &self,
        _: &WorkspaceDatabase,
        tables: &[String],
    ) -> Result<BTreeMap<String, MartSource>, EngineError> {
        Ok(self
            .marts
            .iter()
            .filter(|(k, _)| tables.contains(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }
    async fn mart_columns(
        &self,
        _: &WorkspaceDatabase,
        marts: &[String],
    ) -> Result<BTreeMap<String, Vec<String>>, EngineError> {
        Ok(marts
            .iter()
            .map(|m| (m.clone(), vec!["n".into()]))
            .collect())
    }
    async fn run(
        &self,
        _: &WorkspaceDatabase,
        sql: &str,
        _: u32,
    ) -> Result<QueryResult, EngineError> {
        self.ran.lock().unwrap().push(sql.to_string());
        Ok(QueryResult {
            columns: vec![("n".into(), "UInt64".into())],
            rows: vec![vec![json!(1)]],
            truncated: false,
        })
    }
}

struct Fixture {
    service: QueryService,
    engine: Arc<Engine>,
    policies: Arc<Policies>,
    fga: Arc<Fga>,
    alice: Uuid,
    account: Uuid,
    ws: Uuid,
    open: Uuid,
}

fn fixture() -> Fixture {
    let (alice, ws, open, secret) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut engine = Engine::default();
    for (name, id) in [("open", open), ("secret", secret)] {
        engine.marts.insert(
            name.into(),
            MartSource {
                source_table_id: id,
                snapshot_id: 1,
            },
        );
    }
    let engine = Arc::new(engine);
    let fga = Arc::new(Fga {
        members: BTreeMap::from([
            (STORE.to_string(), vec![alice]),
            (BOOTSTRAP.to_string(), vec![alice]),
        ]),
        ..Fga::default()
    });
    let policies = Arc::new(Policies {
        selectable: vec![open],
        ..Policies::default()
    });
    Fixture {
        service: QueryService::new(KEY.to_vec(), fga.clone(), policies.clone(), engine.clone()),
        engine,
        policies,
        fga,
        alice,
        account: Uuid::new_v4(),
        ws,
        open,
    }
}

/// A data token of `who` in account `acc` (store `store`), workspace `ws`.
fn token(who: Uuid, acc: Uuid, store: &str, ws: Uuid) -> String {
    sign_for_tests(
        KEY,
        &json!({"sub": who, "acc": acc, "ws": ws, "fga_store": store, "exp": 2000, "typ": "data", "aud": "lake-query-gateway"}),
    )
}

fn request(f: &Fixture, who: Uuid, sql: &str) -> QueryRequest {
    QueryRequest {
        token: token(who, f.account, STORE, f.ws),
        sql: sql.into(),
        max_rows: None,
    }
}

#[tokio::test]
async fn runs_selects_over_marts_the_caller_may_select() {
    let f = fixture();
    let out = f
        .service
        .run(&request(&f, f.alice, "SELECT count() FROM open"), 1000)
        .await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(f.engine.ran.lock().unwrap().len(), 1);
}

// covers("AC-SERVE-01")
#[tokio::test]
async fn denies_marts_without_select_and_non_members() {
    let f = fixture();
    let join = "SELECT * FROM open JOIN secret ON open.id = secret.id";
    let denied = f.service.run(&request(&f, f.alice, join), 1000).await;
    assert_eq!(denied, Err(QueryError::PermissionDenied(NO_SELECT.into())));
    let stranger = f
        .service
        .run(&request(&f, Uuid::new_v4(), "SELECT * FROM open"), 1000)
        .await;
    assert!(matches!(stranger, Err(QueryError::PermissionDenied(_))));
    assert!(f.engine.ran.lock().unwrap().is_empty(), "nothing ran");
}

#[tokio::test]
async fn refuses_bad_tokens_writes_and_unknown_tables() {
    let f = fixture();
    let mut expired = request(&f, f.alice, "SELECT 1");
    assert!(matches!(
        f.service.run(&expired, 3000).await,
        Err(QueryError::Unauthenticated(_))
    ));
    expired.token = "dev:alice".into();
    assert!(matches!(
        f.service.run(&expired, 1000).await,
        Err(QueryError::Unauthenticated(_))
    ));
    let write = f
        .service
        .run(&request(&f, f.alice, "DROP TABLE open"), 1000)
        .await;
    assert!(matches!(write, Err(QueryError::Invalid(_))));
    let missing = f
        .service
        .run(&request(&f, f.alice, "SELECT * FROM nope"), 1000)
        .await;
    assert!(matches!(missing, Err(QueryError::NotFound(_))));
    let other_ws = f
        .service
        .run(&request(&f, f.alice, "SELECT * FROM system.users"), 1000)
        .await;
    assert!(matches!(other_ws, Err(QueryError::PermissionDenied(_))));
}

// covers("AC-POL-01")
#[tokio::test]
async fn runs_the_rewritten_query_when_a_policy_applies() {
    let f = fixture();
    let sql = "SELECT n FROM open WHERE n = 2";
    f.service
        .run(&request(&f, f.alice, sql), 1000)
        .await
        .unwrap();
    assert_eq!(
        f.engine.ran.lock().unwrap()[0],
        sql,
        "no policy, no rewrite"
    );
    f.policies.governed.lock().unwrap().push(f.open);
    f.service
        .run(&request(&f, f.alice, sql), 1000)
        .await
        .unwrap();
    let db = WorkspaceDatabase::for_workspace(f.ws).database;
    let expected = format!(
        "SELECT n FROM (SELECT NULL AS \"n\" FROM {db}.open AS lake_policy_source \
         WHERE lake_policy_source.\"n\" > 1) AS open WHERE n = 2"
    );
    assert_eq!(f.engine.ran.lock().unwrap()[1], expected);
    // Removal applies to the next query: nothing is cached.
    f.policies.governed.lock().unwrap().clear();
    f.service
        .run(&request(&f, f.alice, sql), 1000)
        .await
        .unwrap();
    assert_eq!(f.engine.ran.lock().unwrap()[2], sql);
    assert_eq!(f.policies.asked.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn ctes_are_not_marts_and_may_not_shadow_one() {
    let f = fixture();
    let ok = "WITH x AS (SELECT n FROM open) SELECT count() FROM x";
    assert!(f.service.run(&request(&f, f.alice, ok), 1000).await.is_ok());
    let shadow = "WITH secret AS (SELECT n FROM open) SELECT * FROM secret";
    let out = f.service.run(&request(&f, f.alice, shadow), 1000).await;
    assert!(matches!(out, Err(QueryError::Invalid(_))), "{out:?}");
    let constant = f.service.run(&request(&f, f.alice, "SELECT 1"), 1000).await;
    assert!(constant.is_ok());
    assert_eq!(
        f.policies.asked.lock().unwrap().len(),
        1,
        "only the CTE query had marts"
    );
}

// covers("AC-TEN-01")
#[tokio::test]
async fn membership_is_checked_in_the_token_accounts_own_store() {
    let f = fixture();
    f.service
        .run(&request(&f, f.alice, "SELECT count() FROM open"), 1000)
        .await
        .unwrap();
    assert_eq!(*f.fga.asked.lock().unwrap(), vec![STORE.to_string()]);
    // The same principal id and workspace id under another account (its
    // own store) is a stranger there: nothing of account A is served.
    let other = QueryRequest {
        token: token(f.alice, Uuid::new_v4(), "01JACCOUNTBSTORE", f.ws),
        sql: "SELECT count() FROM open".into(),
        max_rows: None,
    };
    let out = f.service.run(&other, 1000).await;
    assert!(
        matches!(out, Err(QueryError::PermissionDenied(_))),
        "{out:?}"
    );
    assert_eq!(
        f.engine.ran.lock().unwrap().len(),
        1,
        "only account A's query ran"
    );
}

// covers("AC-TEN-01")
#[tokio::test]
async fn a_pinned_gateway_serves_only_its_account() {
    let f = fixture();
    let service = QueryService::new(
        KEY.to_vec(),
        f.fga.clone(),
        f.policies.clone(),
        f.engine.clone(),
    )
    .pinned_to(Some(f.account));
    let own = request(&f, f.alice, "SELECT count() FROM open");
    assert!(service.run(&own, 1000).await.is_ok());
    // A valid token of another account, even one whose principal is a
    // member in that account, is refused before anything is asked.
    let foreign = QueryRequest {
        token: token(f.alice, Uuid::new_v4(), STORE, f.ws),
        sql: "SELECT count() FROM open".into(),
        max_rows: None,
    };
    assert_eq!(
        service.run(&foreign, 1000).await,
        Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into()))
    );
    assert_eq!(f.fga.asked.lock().unwrap().len(), 1);
    assert_eq!(f.engine.ran.lock().unwrap().len(), 1);
}

/// A token without account claims (before the phase-5 metastore).
fn bootstrap_request(f: &Fixture, sql: &str) -> QueryRequest {
    QueryRequest {
        token: sign_for_tests(
            KEY,
            &json!({"sub": f.alice, "ws": f.ws, "exp": 2000, "typ": "data", "aud": "lake-query-gateway"}),
        ),
        sql: sql.into(),
        max_rows: None,
    }
}

fn service(f: &Fixture, pinned: Option<Uuid>, bootstrap: bool) -> QueryService {
    QueryService::new(
        KEY.to_vec(),
        f.fga.clone(),
        f.policies.clone(),
        f.engine.clone(),
    )
    .pinned_to(pinned)
    .with_bootstrap_account(bootstrap)
}

#[tokio::test]
async fn a_token_without_an_account_is_the_bootstrap_accounts_when_configured() {
    let f = fixture();
    let out = service(&f, None, true)
        .run(&bootstrap_request(&f, "SELECT count() FROM open"), 1000)
        .await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(*f.fga.asked.lock().unwrap(), vec![BOOTSTRAP.to_string()]);
    // A full token on the same gateway still uses its own account's store.
    service(&f, None, true)
        .run(&request(&f, f.alice, "SELECT count() FROM open"), 1000)
        .await
        .unwrap();
    assert_eq!(f.fga.asked.lock().unwrap()[1], STORE);
}

#[tokio::test]
async fn a_token_without_an_account_is_refused_without_a_bootstrap_store() {
    let f = fixture();
    let out = service(&f, None, false)
        .run(&bootstrap_request(&f, "SELECT count() FROM open"), 1000)
        .await;
    assert_eq!(out, Err(QueryError::Unauthenticated(NO_ACCOUNT.into())));
    assert!(f.fga.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_pinned_gateway_refuses_tokens_without_an_account() {
    let f = fixture();
    let out = service(&f, Some(f.account), true)
        .run(&bootstrap_request(&f, "SELECT count() FROM open"), 1000)
        .await;
    assert_eq!(out, Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into())));
    assert!(f.fga.asked.lock().unwrap().is_empty());
    assert!(f.engine.ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_token_with_half_an_account_is_refused() {
    let f = fixture();
    for claims in [
        json!({"sub": f.alice, "acc": f.account, "ws": f.ws, "exp": 2000, "typ": "data", "aud": "lake-query-gateway"}),
        json!({"sub": f.alice, "fga_store": STORE, "ws": f.ws, "exp": 2000, "typ": "data", "aud": "lake-query-gateway"}),
    ] {
        let request = QueryRequest {
            token: sign_for_tests(KEY, &claims),
            sql: "SELECT count() FROM open".into(),
            max_rows: None,
        };
        let out = service(&f, None, true).run(&request, 1000).await;
        assert!(
            matches!(out, Err(QueryError::Unauthenticated(_))),
            "{out:?}"
        );
    }
    assert!(f.fga.asked.lock().unwrap().is_empty());
}
