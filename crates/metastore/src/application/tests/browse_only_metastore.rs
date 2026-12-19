//! browse_only of a page of metastore-level objects (lake_catalog
//! application::browse::mark_objects): a manager of the metastore is
//! answered by two questions about the metastore per page, any other caller
//! row by row in one explain call per page; the declared checks are the same
//! either way and decide which rows are listed.

use std::collections::HashSet;

use super::fakes::{Call, Harness, harness};
use super::phase9::new_object;
use super::{ext, int, seed};
use lake_catalog::domain::SecurableKind;
use lake_kernel::application::PageRequest;
use lake_kernel::domain::Principal;
use lake_kernel::domain::tuple::user;
use uuid::Uuid;

const CONNECTION: SecurableKind = SecurableKind::Connection;
/// Connections beyond the seed's: several pages at the fakes' scan
/// budget of three candidates per request.
const MORE: usize = 7;
/// Questions browse_only asks of one connection row.
const ROW: [&str; 3] = [
    "can_use_connection",
    "can_create_foreign_catalog",
    "can_manage",
];

async fn seeded() -> Harness {
    let h = harness();
    seed(&h).await;
    let admin = int("admin");
    for i in 0..MORE {
        let req = new_object(CONNECTION, &format!("conn_{i}"));
        h.services.objects.create(&admin, req).await.unwrap();
    }
    h
}

fn deny_on(h: &Harness, relation: &str, object: String) {
    let on = (relation.to_string(), object);
    h.authz.denied_on.lock().unwrap().push(on);
}

/// One full listing: its rows, explain calls and questions, and checks.
struct Listing {
    rows: Vec<(String, bool)>,
    pages: usize,
    metastore: Uuid,
    explain_batches: usize,
    asked: Vec<(String, String, String)>,
    checks: HashSet<Call>,
}

async fn list_browsed(h: &Harness, p: &Principal) -> Listing {
    h.authz.take();
    *h.authz.explain_batches.lock().unwrap() = 0;
    h.authz.explained.lock().unwrap().clear();
    let (mut rows, mut pages, mut metastore, mut token) = (Vec::new(), 0, Uuid::nil(), None);
    loop {
        let req = PageRequest {
            max_results: None,
            page_token: token,
        };
        let o = &h.services.objects;
        let (page, next) = o
            .list_browsed(p, CONNECTION, (None, None), req)
            .await
            .unwrap();
        pages += usize::from(!page.is_empty());
        for b in page {
            metastore = b.item.parent.metastore_id;
            rows.push((b.item.name, b.browse_only));
        }
        match next {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    let asked = (h.authz.explained.lock().unwrap().iter())
        .map(|(subject, q)| (subject.clone(), q.relation.clone(), q.object.clone()))
        .collect();
    Listing {
        rows,
        pages,
        metastore,
        explain_batches: *h.authz.explain_batches.lock().unwrap(),
        asked,
        checks: h.authz.take().into_iter().collect(),
    }
}

/// The rows and checks of the plain listing (without browse_only).
async fn plain(h: &Harness, p: &Principal) -> (usize, HashSet<Call>) {
    h.authz.take();
    let (mut rows, mut token) = (0, None);
    loop {
        let req = PageRequest {
            max_results: None,
            page_token: token,
        };
        let o = &h.services.objects;
        let (page, next) = o.list(p, CONNECTION, (None, None), req).await.unwrap();
        rows += page.len();
        match next {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    (rows, h.authz.take().into_iter().collect())
}

fn metastore_questions(p: &str, metastore: Uuid) -> Vec<(String, String, String)> {
    ["can_manage", "can_read_metadata"]
        .map(|r| (user(p), r.to_string(), format!("metastore:{metastore}")))
        .to_vec()
}

#[tokio::test]
async fn a_metastore_manager_is_asked_about_the_metastore_never_per_row() {
    let h = seeded().await;
    let admin = int("admin");
    let (rows, plain) = plain(&h, &admin).await;
    let got = list_browsed(&h, &admin).await;
    assert!(rows > MORE);
    assert_eq!(got.rows.len(), rows);
    assert!(got.rows.iter().all(|(_, browse_only)| !browse_only));
    assert!(got.pages > 1, "the listing spans pages");
    assert_eq!(got.checks, plain, "browse_only adds no check");
    // One explain per page, two questions each, none about a row.
    assert_eq!(got.explain_batches, got.pages);
    let page = metastore_questions("admin", got.metastore);
    let expected: Vec<_> = (0..got.pages).flat_map(|_| page.clone()).collect();
    assert_eq!(got.asked, expected);
}

#[tokio::test]
async fn any_other_caller_is_asked_per_row_in_one_batch_per_page() {
    let h = seeded().await;
    let eve = ext("eve");
    // MANAGE on no object or metastore; USE CONNECTION on every connection
    // but conn_3, and no CREATE FOREIGN CATALOG: conn_3 is browse-only.
    h.authz
        .denied
        .lock()
        .unwrap()
        .extend(["can_manage", "can_create_foreign_catalog"].map(String::from));
    let conn_3 = (h.mem.lock().unwrap().phase9.objects.iter())
        .find(|o| o.name == "conn_3")
        .map(|o| o.id)
        .unwrap();
    deny_on(&h, "can_use_connection", format!("connection:{conn_3}"));
    let (_, plain) = plain(&h, &eve).await;
    let got = list_browsed(&h, &eve).await;
    assert_eq!(got.checks, plain, "browse_only adds no check");
    let browse_only: Vec<&str> = (got.rows.iter())
        .filter(|(_, b)| *b)
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(browse_only, ["conn_3"]);
    // Per page: the metastore questions, then every row's in one batch.
    assert_eq!(got.explain_batches, 2 * got.pages);
    let rows = got
        .asked
        .iter()
        .filter(|(_, _, o)| o.starts_with("connection:"));
    assert_eq!(rows.count(), ROW.len() * got.rows.len());
    for (subject, relation, object) in &got.asked {
        assert_eq!(subject, &user("eve"));
        if object.starts_with("connection:") {
            assert!(ROW.contains(&relation.as_str()), "{relation}");
        }
    }
}

#[tokio::test]
async fn both_metastore_questions_are_needed_to_skip_the_rows() {
    let h = seeded().await;
    let admin = int("admin");
    let metastore = list_browsed(&h, &admin).await.metastore;
    // An admin outside an attached workspace (no READ METADATA there), and
    // a READ METADATA holder who is not its admin: both asked per row.
    for relation in ["can_read_metadata", "can_manage"] {
        h.authz.denied_on.lock().unwrap().clear();
        deny_on(&h, relation, format!("metastore:{metastore}"));
        let got = list_browsed(&h, &admin).await;
        assert!(got.rows.len() > MORE, "{relation}");
        let per_row = (got.asked.iter())
            .filter(|(_, _, o)| o.starts_with("connection:"))
            .count();
        assert_eq!(per_row, ROW.len() * got.rows.len(), "{relation}");
        // The fake still grants MANAGE on every row: none is browse-only.
        assert!(got.rows.iter().all(|(_, b)| !b), "{relation}");
    }
}
