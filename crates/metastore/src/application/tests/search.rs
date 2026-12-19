//! searchObjects and updateTable (phase 14) over the fakes.

use lake_catalog::application::iceberg::UpdateTable;
use lake_kernel::application::AppError;
use lake_kernel::domain::Principal;

use super::ai::{deny, seeded};
use super::fakes::Harness;
use super::{ext, int};
use crate::application::search::SearchRequest;
use crate::domain::search::{MatchTier, SearchKind};

type Outcome = Option<Result<(), AppError>>;

fn query(q: &str) -> SearchRequest {
    SearchRequest {
        query: q.into(),
        ..Default::default()
    }
}

/// Give every catalog object of the seed a comment with `word`, so one
/// query reaches every type (the "chat" endpoint matches by name).
fn comment_everything(h: &Harness, word: &str) {
    let mut mem = h.mem.lock().unwrap();
    let text = Some(format!("Seeded for the {word} search"));
    mem.catalogs
        .iter_mut()
        .for_each(|c| c.comment = text.clone());
    mem.schemas
        .iter_mut()
        .for_each(|s| s.comment = text.clone());
    mem.tables.iter_mut().for_each(|t| t.comment = text.clone());
    mem.phase9
        .objects
        .iter_mut()
        .for_each(|o| o.comment = text.clone());
}

/// The recording guard's drivers: one search reaches every type, so every
/// declared filter runs after the one workspace gate.
pub async fn drive_search(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services;
    Some(match op {
        "searchObjects" => {
            comment_everything(h, "chat");
            s.search.search(p, query("chat")).await.map(drop)
        }
        "updateTable" => {
            let req = UpdateTable {
                comment: Some("Orders, one row each".into()),
                columns: vec![("id".into(), "Order id".into())],
            };
            s.iceberg.update_table(p, "c.s.t", req).await.map(drop)
        }
        _ => return None,
    })
}

fn names(r: &crate::application::search::SearchResults) -> Vec<(SearchKind, String)> {
    r.hits
        .iter()
        .map(|h| (h.kind, h.full_name.clone()))
        .collect()
}

#[tokio::test]
async fn search_finds_every_type_ranked_with_facets() {
    let h = seeded().await;
    let s = &h.services.search;
    let r = s.search(&ext("eve"), query("c.s")).await.unwrap();
    let found = names(&r);
    assert_eq!(
        found.first(),
        Some(&(SearchKind::Schema, "c.s".to_string()))
    );
    for kind in [
        SearchKind::Table,
        SearchKind::Volume,
        SearchKind::Function,
        SearchKind::RegisteredModel,
        SearchKind::VectorIndex,
    ] {
        let count = r.facets.iter().find(|(k, _)| *k == kind).unwrap().1;
        assert!(count > 0, "{kind:?}: {:?}", r.facets);
    }
    // The tables behind vector indexes are found as indexes, not tables.
    assert!(!found.contains(&(SearchKind::Table, "c.s.docs_idx".into())));
    let r = s.search(&ext("eve"), query("chat")).await.unwrap();
    assert_eq!(r.hits[0].kind, SearchKind::ServingEndpoint);
    assert_eq!(r.hits[0].tier, MatchTier::Exact);
    let only = SearchRequest {
        types: vec![SearchKind::Table],
        ..query("c.s")
    };
    let r = s.search(&ext("eve"), only).await.unwrap();
    assert!(r.hits.iter().all(|h| h.kind == SearchKind::Table));
    assert!(
        r.facets
            .iter()
            .any(|(k, n)| *k == SearchKind::Schema && *n == 1)
    );
    let semantic = SearchRequest {
        mode: Some("semantic".into()),
        ..query("c")
    };
    let err = s.search(&ext("eve"), semantic).await.unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
}

// covers("AC-AI14-12")
#[tokio::test]
async fn search_never_returns_what_the_caller_may_not_browse() {
    let h = seeded().await;
    let s = &h.services.search;
    deny(&h, "can_read_metadata");
    deny(&h, "can_view");
    let r = s.search(&ext("eve"), query("c.s")).await.unwrap();
    let kinds: Vec<SearchKind> = r.hits.iter().map(|h| h.kind).collect();
    // Indexes need SELECT, which is still held; nothing READ METADATA guards is left.
    assert!(
        kinds.iter().all(|k| *k == SearchKind::VectorIndex),
        "{kinds:?}"
    );
    assert_eq!(
        r.facets.iter().map(|(_, n)| n).sum::<usize>(),
        kinds.len(),
        "facets count only visible results"
    );
    deny(&h, "can_select");
    deny(&h, "can_browse");
    for q in ["c", "c.s", "chat", "docs"] {
        let r = s.search(&ext("eve"), query(q)).await.unwrap();
        assert!(r.hits.is_empty(), "{q}: {:?}", names(&r));
    }
}

// covers("AC-AI14-13")
#[tokio::test]
async fn update_table_sets_table_and_column_comments_for_modify_holders() {
    let h = seeded().await;
    let ice = &h.services.iceberg;
    let req = UpdateTable {
        comment: Some(" Orders ".into()),
        columns: vec![("ID".into(), "Order id".into())],
    };
    let t = ice.update_table(&int("ann"), "c.s.t", req).await.unwrap();
    assert_eq!(t.comment.as_deref(), Some("Orders"));
    let fields = &t.metadata.as_ref().unwrap()["schemas"];
    let docs: Vec<_> = fields
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["fields"][0]["doc"].as_str())
        .collect();
    assert_eq!(docs, ["Order id"]);
    // Clearing goes through the same commit; unknown columns are refused.
    let clear = UpdateTable {
        comment: Some(String::new()),
        columns: vec![],
    };
    let t = ice.update_table(&int("ann"), "c.s.t", clear).await.unwrap();
    assert_eq!(t.comment, None);
    let bad = UpdateTable {
        comment: None,
        columns: vec![("nope".into(), "x".into())],
    };
    let err = ice
        .update_table(&int("ann"), "c.s.t", bad)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidParameter(_)), "{err:?}");
    // Without MODIFY nothing is written, and no column name leaks.
    deny(&h, "can_modify");
    let req = UpdateTable {
        comment: Some("x".into()),
        columns: vec![("nope".into(), "x".into())],
    };
    let err = ice
        .update_table(&int("bob"), "c.s.t", req)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::PermissionDenied(_)), "{err:?}");
}
