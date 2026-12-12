//! The per-process list budget (checks::ListBudget): list requests of all
//! callers share LIST_PERMITS, single checks never wait for them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};

use super::Store;
use super::checks::{Call, LIST_PERMITS, ListBudget};
use lake_kernel::domain::RelationTuple;
use lake_kernel::ports::Consistency;

#[derive(Default)]
struct Load {
    now: AtomicUsize,
    peak: AtomicUsize,
}

/// A fake OpenFGA whose batch checks take 100 ms each and count how many
/// run at once; single checks answer at once.
async fn slow_openfga(load: Arc<Load>) -> String {
    async fn batch(State(load): State<Arc<Load>>, Json(b): Json<Value>) -> Json<Value> {
        let now = load.now.fetch_add(1, Ordering::SeqCst) + 1;
        load.peak.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(100)).await;
        load.now.fetch_sub(1, Ordering::SeqCst);
        let mut result = serde_json::Map::new();
        for c in b["checks"].as_array().unwrap() {
            let id = c["correlation_id"].as_str().unwrap().to_string();
            result.insert(id, json!({"allowed": true}));
        }
        Json(json!({ "result": result }))
    }
    let app = Router::new()
        .route("/stores/s/batch-check", post(batch))
        .route(
            "/stores/s/check",
            post(|| async { Json(json!({"allowed": true})) }),
        )
        .with_state(load);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn tuples(n: usize) -> Vec<RelationTuple> {
    (0..n)
        .map(|i| RelationTuple::new("user:u", "can_browse", format!("doc:{i}")))
        .collect()
}

#[tokio::test]
async fn lists_share_one_budget_and_single_checks_skip_it() {
    let load = Arc::new(Load::default());
    let base = slow_openfga(load.clone()).await;
    let http = reqwest::Client::new();
    let store = Store {
        id: "s".into(),
        model_id: "m".into(),
    };
    let lists = ListBudget::new(LIST_PERMITS);
    let call = Call {
        http: &http,
        base: &base,
        store: &store,
        context: &[],
        consistency: Consistency::MinimizeLatency,
        lists: &lists,
    };
    let (a, b) = (tuples(80), tuples(80));
    let single = RelationTuple::new("user:u", "can_create_catalog", "metastore:m");
    let lists_done = async {
        let (x, y) = tokio::join!(call.check_many(&a), call.check_many(&b));
        (x.unwrap(), y.unwrap())
    };
    let single_done = async {
        // Asked while both lists hold or wait for the budget.
        tokio::time::sleep(Duration::from_millis(30)).await;
        let started = Instant::now();
        let allowed = call.check(&single).await.unwrap();
        (allowed, started.elapsed())
    };
    let ((x, y), (allowed, took)) = tokio::join!(lists_done, single_done);
    assert_eq!((x.len(), y.len()), (80, 80));
    assert!(x.iter().chain(&y).all(|v| *v));
    assert_eq!(load.peak.load(Ordering::SeqCst), LIST_PERMITS);
    assert!(allowed);
    assert!(took < Duration::from_millis(100), "{took:?}");
}
