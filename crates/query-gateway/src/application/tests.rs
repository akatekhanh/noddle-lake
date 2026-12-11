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
    selectable: Vec<Uuid>,
}

#[async_trait::async_trait]
impl Authorizer for Fga {
    async fn is_member(&self, p: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(self.members.contains(&p))
    }
    async fn can_select(&self, _: Uuid, _: Uuid, table: Uuid) -> Result<bool, AuthzError> {
        Ok(self.selectable.contains(&table))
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
    alice: Uuid,
    ws: Uuid,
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
        selectable: vec![open],
    };
    Fixture {
        service: QueryService::new(KEY.to_vec(), Arc::new(fga), engine.clone()),
        engine,
        alice,
        ws,
    }
}

fn request(f: &Fixture, who: Uuid, sql: &str) -> QueryRequest {
    QueryRequest {
        token: sign_for_tests(KEY, &json!({"sub": who, "ws": f.ws, "exp": 2000})),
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
