//! Labels and dataset appends over in-process fakes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use uuid::Uuid;

use super::{ReviewDeps, ReviewService};
use crate::application::system_clock;
use crate::domain::AiError;
use crate::domain::review::AssessmentRequest;
use crate::domain::rows::{Cell, TableKind};
use crate::ports::agents::{DatasetSession, ReviewControl, ReviewSession};
use crate::ports::{
    Authorizer, AuthzError, Cancel, EngineRun, LakeRow, LakeRows, StoreRef, WarehouseEngine,
};
use lake_query_gateway::application::gate::TokenGate;
use lake_query_gateway::domain::statements::Rows;
use lake_query_gateway::ports::warehouse::{EngineFailure, EngineOutput};

const KEY: &[u8] = b"review-test-data-token-key-review-test";
const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";

fn token() -> String {
    let claims = json!({"sub": Uuid::new_v4(), "ws": Uuid::new_v4(), "acc": Uuid::new_v4(),
        "fga_store": "S", "exp": chrono::Utc::now().timestamp() + 600, "typ": "data",
        "aud": "lake-query-gateway"});
    let body = URL_SAFE_NO_PAD.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(KEY).unwrap();
    mac.update(body.as_bytes());
    format!(
        "{body}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

#[derive(Default)]
struct World {
    rows: Mutex<Vec<LakeRow>>,
    modify: bool,
    select: bool,
    table_exists: bool,
    sql: Mutex<Vec<String>>,
}

struct Fake(Arc<World>);

#[async_trait::async_trait]
impl ReviewControl for Fake {
    async fn review_session(
        &self,
        _: &str,
        endpoint: &str,
        create: bool,
    ) -> Result<ReviewSession, AiError> {
        let exists = create || self.0.table_exists;
        Ok(ReviewSession {
            principal: "sme".into(),
            endpoint: endpoint.into(),
            assessments_table: exists.then(|| "main.ai.agent_assessments".into()),
            assessments_table_id: exists.then(Uuid::nil),
            writer_token: create.then(|| "creator-token".into()),
            reader_token: "sme-token".into(),
        })
    }
    async fn dataset_session(&self, _: &str, table: &str) -> Result<DatasetSession, AiError> {
        if !self.0.modify {
            return Err(AiError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have MODIFY on table {table}."
            )));
        }
        Ok(DatasetSession {
            principal: "sme".into(),
            table: table.into(),
            table_id: Uuid::nil(),
            columns: vec![
                "request".into(),
                "expected_response".into(),
                "source_trace_id".into(),
            ],
            catalog_token: "sme-token".into(),
        })
    }
}

impl LakeRows for Fake {
    fn push(&self, row: LakeRow) {
        self.0.rows.lock().unwrap().push(row);
    }
}

#[async_trait::async_trait]
impl Authorizer for Fake {
    async fn is_member(&self, _: StoreRef<'_>, _: Uuid, _: Uuid) -> Result<bool, AuthzError> {
        Ok(true)
    }
    async fn holds(
        &self,
        _: StoreRef<'_>,
        _: (Uuid, Uuid),
        _: &str,
        _: &str,
    ) -> Result<bool, AuthzError> {
        Ok(self.0.select)
    }
}

#[async_trait::async_trait]
impl WarehouseEngine for Fake {
    async fn run(&self, run: EngineRun, _: Cancel) -> Result<EngineOutput, EngineFailure> {
        assert_eq!(run.catalog_token, "sme-token");
        self.0.sql.lock().unwrap().push(run.sql);
        let row = vec![
            json!("a1"),
            json!(TRACE),
            json!("up"),
            Value::Null,
            Value::Null,
            json!("q"),
            json!("r"),
            json!("sme"),
            json!(7),
        ];
        Ok(EngineOutput {
            rows: Rows {
                columns: vec![],
                rows: vec![row],
                truncated: false,
            },
            profile: None,
        })
    }
}

fn service(world: World) -> (ReviewService, Arc<World>) {
    let w = Arc::new(world);
    let f = Arc::new(Fake(w.clone()));
    let s = ReviewService::new(ReviewDeps {
        gate: TokenGate::new(KEY.to_vec()),
        authorizer: f.clone(),
        control: f.clone(),
        engine: f.clone(),
        rows: f,
        clock: system_clock(),
    });
    (s, w)
}

fn label(dataset: Option<&str>) -> AssessmentRequest {
    serde_json::from_value(
        json!({"trace_id": TRACE, "rating": "up", "rationale": "right",
        "request": "total?", "response": "42", "dataset": dataset}),
    )
    .unwrap()
}

// covers("AC-AI17-06")
#[tokio::test]
async fn a_label_goes_to_the_assessments_table_as_the_creator() {
    let (s, w) = service(World::default());
    let done = s.assess(&token(), "agent", label(None)).await.unwrap();
    assert_eq!(done.appended_to, None);
    let rows = w.rows.lock().unwrap().clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].table, "main.ai.agent_assessments");
    assert_eq!(rows[0].kind, TableKind::Assessments);
    assert_eq!(rows[0].token, "creator-token");
    assert!(
        rows[0]
            .cells
            .contains(&("labeler", Cell::Text(Some("sme".into()))))
    );
}

// covers("AC-AI17-06")
#[tokio::test]
async fn adding_to_a_dataset_needs_modify_and_writes_as_the_labeler() {
    let (s, w) = service(World::default());
    let err = s
        .assess(&token(), "agent", label(Some("main.eval.qa")))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AiError::PermissionDenied(m) if m.contains("MODIFY")),
        "{err:?}"
    );
    assert!(
        w.rows.lock().unwrap().is_empty(),
        "nothing is written when refused"
    );

    let (s, w) = service(World {
        modify: true,
        ..Default::default()
    });
    let done = s
        .assess(&token(), "agent", label(Some("main.eval.qa")))
        .await
        .unwrap();
    assert_eq!(done.appended_to.as_deref(), Some("main.eval.qa"));
    let rows = w.rows.lock().unwrap().clone();
    let example = rows.iter().find(|r| r.kind == TableKind::Dataset).unwrap();
    assert_eq!(example.token, "sme-token");
    assert_eq!(example.cells.len(), 3);
    assert!(
        example
            .cells
            .contains(&("expected_response", Cell::Text(Some("42".into()))))
    );
    let n = s
        .append(
            &token(),
            "main.eval.qa",
            vec![serde_json::from_value(json!({"request": "a"})).unwrap()],
        )
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(s.append(&token(), "main.eval.qa", vec![]).await.is_err());
}

#[tokio::test]
async fn labels_are_read_as_the_caller_with_select() {
    let (s, _) = service(World::default());
    assert!(
        s.list(&token(), "agent", None, None)
            .await
            .unwrap()
            .is_empty()
    );
    let (s, _) = service(World {
        table_exists: true,
        ..Default::default()
    });
    let err = s.list(&token(), "agent", None, None).await.unwrap_err();
    assert!(matches!(err, AiError::PermissionDenied(_)));
    let (s, w) = service(World {
        table_exists: true,
        select: true,
        ..Default::default()
    });
    let got = s
        .list(&token(), "agent", Some(TRACE), Some(5))
        .await
        .unwrap();
    assert_eq!((got.len(), got[0].at), (1, 7));
    assert!(w.sql.lock().unwrap()[0].contains(TRACE));
    assert!(s.list(&token(), "agent", None, Some(0)).await.is_err());
}
