//! listCatalogs filters before it pages (R-09, AC-LIST-01): candidates are
//! checked in name order, a page holds up to max_results visible catalogs,
//! one request checks at most the scan budget (3 in the fakes), and the
//! token continues after the last candidate checked.

use super::fakes::{Harness, harness};
use super::{ext, int, seed};
use lake_catalog::application::catalogs::CreateCatalog;
use lake_kernel::application::PageRequest;
use lake_kernel::domain::Principal;

/// One listCatalogs page: the names and the token.
async fn page(
    h: &Harness,
    p: &Principal,
    max: i64,
    token: Option<String>,
) -> (Vec<String>, Option<String>) {
    let req = PageRequest {
        max_results: Some(max),
        page_token: token,
    };
    let (items, next) = h.services.catalogs.list_catalogs(p, req).await.unwrap();
    (items.into_iter().map(|c| c.name).collect(), next)
}

/// Every catalog `p` may see, by following the tokens, with the pages.
async fn all_pages(h: &Harness, p: &Principal, max: i64) -> Vec<Vec<String>> {
    let (mut pages, mut token) = (Vec::new(), None);
    loop {
        let (names, next) = page(h, p, max, token).await;
        pages.push(names);
        match next {
            Some(t) => token = Some(t),
            None => return pages,
        }
    }
}

/// The catalog objects one call checked, and with which relation.
fn checked(h: &Harness) -> Vec<(String, String)> {
    h.authz
        .take()
        .into_iter()
        .filter(|c| c.filter && c.object_type == "catalog")
        .map(|c| (c.relation, c.object))
        .collect()
}

#[tokio::test]
async fn many_hidden_catalogs_before_the_visible_ones_cost_bounded_pages() {
    let h = harness();
    seed(&h).await;
    let (admin, eve) = (int("admin"), ext("eve"));
    for name in (0..20)
        .map(|i| format!("a{i:02}"))
        .chain((0..5).map(|i| format!("z{i}")))
    {
        let req = CreateCatalog {
            name,
            ..Default::default()
        };
        h.services
            .catalogs
            .create_catalog(&admin, req)
            .await
            .unwrap();
    }
    // Hide every catalog but the z ones, on the relation the filter asks.
    h.authz.take();
    let everything: Vec<String> = all_pages(&h, &eve, 0).await.concat();
    let calls = checked(&h);
    assert_eq!(calls.len(), everything.len(), "one check per catalog");
    let hidden = everything
        .iter()
        .zip(&calls)
        .filter(|(n, _)| !n.starts_with('z'));
    let deny: Vec<(String, String)> = hidden.map(|(_, c)| c.clone()).collect();
    assert!(deny.len() >= 20, "{everything:?}");
    h.authz.denied_on.lock().unwrap().extend(deny);

    let (mut pages, mut token) = (Vec::new(), None);
    loop {
        let (names, next) = page(&h, &eve, 2, token).await;
        assert!(
            checked(&h).len() <= 3,
            "one request checks at most the budget"
        );
        pages.push(names);
        match next {
            Some(t) => token = Some(t),
            None => break,
        }
    }
    let shown: Vec<&String> = pages.iter().flatten().collect();
    assert_eq!(shown, ["z0", "z1", "z2", "z3", "z4"], "each once, in order");
    // Past the hidden ones, a page holds max_results visible catalogs
    // (only the first may stop at the budget, only the last run out).
    let filled: Vec<usize> = pages.iter().map(Vec::len).filter(|n| *n > 0).collect();
    assert!(
        filled[1..filled.len() - 1].iter().all(|n| *n == 2),
        "{filled:?}"
    );
    assert!(pages.iter().take_while(|p| p.is_empty()).count() >= 6);
}
