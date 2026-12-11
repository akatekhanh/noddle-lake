//! QueryService against in-memory fakes.

use super::query::{NO_SELECT, QueryError, QueryRequest, QueryService};
use crate::domain::mart::{MartSource, WorkspaceDatabase};
use crate::domain::token::sign_for_tests;
use crate::ports::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const KEY: &[u8] = b"k";

struct Fga {
    members: Vec<Uuid>,
}

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, p: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(self.members.contains(&p))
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
    alice: Uuid,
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
    let fga = Fga {
        members: vec![alice],
    };
    let policies = Arc::new(Policies {
        selectable: vec![open],
        ..Policies::default()
    });
    Fixture {
        service: QueryService::new(
            KEY.to_vec(),
            Arc::new(fga),
            policies.clone(),
            engine.clone(),
        ),
        engine,
        policies,
        alice,
        ws,
        open,
    }
}

fn request(f: &Fixture, who: Uuid, sql: &str) -> QueryRequest {
    QueryRequest {
        token: sign_for_tests(
            KEY,
            &json!({"sub": who, "ws": f.ws, "exp": 2000, "typ": "data", "aud": "lake-query-gateway"}),
        ),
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
