//! Hard caps at compute start and the list-price source, over the same
//! world as the other billing tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use uuid::Uuid;

use super::{ACCOUNT, World, t, world};
use crate::adapters::fake_provider::FakeSettlement;
use crate::application::caps::HardCaps;
use crate::domain::budgets::BudgetDraft;
use crate::domain::caps::ComputeStart;
use crate::domain::price_book::{NewPriceVersion, PriceEntry};
use crate::ports::{AccountState, BudgetStore};
use lake_kernel::application::AppError;

fn caps(w: &World) -> HardCaps {
    let budgets: Arc<dyn BudgetStore> = w.store.clone();
    HardCaps::new(budgets, w.clock.clone())
}

fn budget(amount_micros: i64, hard_cap: bool) -> BudgetDraft {
    BudgetDraft {
        name: "workspace three".into(),
        scope_kind: "workspace".into(),
        scope_value: Some(Uuid::from_u128(3).to_string()),
        amount_micros,
        thresholds: Some(vec![100]),
        hard_cap,
    }
}

#[tokio::test]
async fn a_reached_hard_cap_refuses_starts_until_the_budget_is_raised() {
    let w = world(FakeSettlement::Always, AccountState::Active);
    w.billing.prices.seed_dev().await.unwrap();
    w.at("2026-11-05T00:00:00Z");
    let b = w
        .billing
        .budgets
        .create(ACCOUNT, &budget(5_000_000, true), "admin")
        .await
        .unwrap();
    let tags = BTreeMap::new();
    let start = |ws: u128, default_compute: bool| ComputeStart {
        workspace_id: Uuid::from_u128(ws),
        tags: &tags,
        default_compute,
    };
    let caps = caps(&w);
    caps.admit_start(ACCOUNT, &start(3, false)).await.unwrap();
    w.usage("2026-11-02T10:00:00Z", "compute", 6.0);
    w.billing.rating.run().await.unwrap();
    w.billing.budgets.evaluate().await.unwrap();
    let refused = caps.admit_start(ACCOUNT, &start(3, false)).await;
    match refused {
        Err(AppError::ResourceExhausted(m)) => assert!(m.contains("workspace three"), "{m}"),
        other => panic!("expected RESOURCE_EXHAUSTED, got {other:?}"),
    }
    caps.admit_start(ACCOUNT, &start(4, false)).await.unwrap();
    caps.admit_start(ACCOUNT, &start(3, true)).await.unwrap();
    let raised = w
        .billing
        .budgets
        .update(ACCOUNT, b.budget.id, &budget(50_000_000, true))
        .await
        .unwrap();
    assert!(!raised.capped);
    caps.admit_start(ACCOUNT, &start(3, false)).await.unwrap();
    let lowered = w
        .billing
        .budgets
        .update(ACCOUNT, b.budget.id, &budget(1_000_000, true))
        .await
        .unwrap();
    assert!(lowered.capped, "a write evaluates the cap at once");
    assert!(caps.admit_start(ACCOUNT, &start(3, false)).await.is_err());
    w.at("2026-12-01T00:00:00Z");
    caps.admit_start(ACCOUNT, &start(3, false)).await.unwrap();
}

#[tokio::test]
async fn list_prices_follow_new_versions_and_unchanged_ones_are_not_rewritten() {
    let w = world(FakeSettlement::Always, AccountState::Active);
    w.billing.prices.seed_dev().await.unwrap();
    let first = w.billing.list_prices.sync().await.unwrap();
    assert!(first > 0);
    assert_eq!(w.billing.list_prices.sync().await.unwrap(), 0);
    let rows = w.store.all_list_prices();
    assert!(rows.iter().all(|(_, r)| r.account_id == ACCOUNT
        && r.book == "pay_as_you_go"
        && r.mode == crate::domain::meters::Mode::Saas
        && r.effective_until.is_none()));
    w.at("2026-11-10T08:30:00Z");
    let request = NewPriceVersion {
        book: "pay_as_you_go".into(),
        plan: "pay_as_you_go".into(),
        mode: "saas".into(),
        effective_from: None,
        currency: "usd".into(),
        entries: vec![PriceEntry {
            meter: "compute".into(),
            keys: Default::default(),
            unit_price_micros: 3_000_000,
        }],
        monthly_fees: vec![],
        note: "raise".into(),
    };
    w.billing
        .prices
        .create_version(&request, "bill")
        .await
        .unwrap();
    let written = w.billing.list_prices.sync().await.unwrap();
    assert_eq!(written, first + 1, "the old rows end, one new row starts");
    let rows = w.store.all_list_prices();
    let ended = rows.iter().filter(|(_, r)| r.version == 1).count();
    assert_eq!(ended, usize::try_from(first).unwrap());
    assert!(
        rows.iter()
            .filter(|(_, r)| r.version == 1)
            .all(|(_, r)| r.effective_until == Some(t("2026-11-10T09:00:00Z")))
    );
}
