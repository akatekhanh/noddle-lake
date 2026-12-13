//! The billing services end to end over the in-memory store, the fake
//! provider, a fake account registry and a hand-moved clock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Map, json};
use uuid::Uuid;

use crate::adapters::fake_provider::{FakeProvider, FakeSettlement};
use crate::adapters::memory::MemBillingStore;
use crate::application::{Billing, BillingDeps, BillingPorts, BillingSettings};
use crate::domain::budgets::BudgetDraft;
use crate::domain::credits::CreditGrant;
use crate::domain::invoices::InvoiceStatus;
use crate::domain::meters::Mode;
use crate::domain::price_book::{NewPriceVersion, PriceEntry};
use crate::domain::rating::UsageLine;
use crate::ports::{AccountDirectory, AccountState, BillableAccount};
use lake_kernel::application::AppResult;
use lake_kernel::ports::{Clock, IdGenerator};

mod caps_and_prices;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

struct TestClock(Mutex<DateTime<Utc>>);

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

struct Ids(AtomicU64);

impl IdGenerator for Ids {
    fn new_id(&self) -> Uuid {
        Uuid::from_u128(u128::from(self.0.fetch_add(1, Ordering::SeqCst)) + 1_000)
    }
}

#[derive(Default)]
struct Directory(Mutex<Vec<BillableAccount>>);

impl Directory {
    fn state(&self, id: Uuid) -> AccountState {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|a| a.id == id)
            .unwrap()
            .state
    }

    fn set(&self, id: Uuid, from: &[AccountState], to: AccountState) -> bool {
        let mut all = self.0.lock().unwrap();
        let Some(a) = all.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        if !from.contains(&a.state) {
            return false;
        }
        a.state = to;
        true
    }
}

#[async_trait]
impl AccountDirectory for Directory {
    async fn accounts(&self) -> AppResult<Vec<BillableAccount>> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn account(&self, id: Uuid) -> AppResult<Option<BillableAccount>> {
        Ok(self.0.lock().unwrap().iter().find(|a| a.id == id).cloned())
    }

    async fn suspend(&self, id: Uuid, _reason: &str) -> AppResult<bool> {
        Ok(self.set(
            id,
            &[AccountState::Trial, AccountState::Active],
            AccountState::Suspended,
        ))
    }

    async fn reinstate(&self, id: Uuid, to: AccountState, _reason: &str) -> AppResult<bool> {
        Ok(self.set(id, &[AccountState::Suspended], to))
    }

    async fn end_trial(&self, id: Uuid) -> AppResult<bool> {
        Ok(self.set(id, &[AccountState::Trial], AccountState::Active))
    }
}

struct World {
    billing: Billing,
    store: Arc<MemBillingStore>,
    clock: Arc<TestClock>,
    directory: Arc<Directory>,
    seq: AtomicU64,
}

const ACCOUNT: Uuid = Uuid::from_u128(7);

fn world(settlement: FakeSettlement, state: AccountState) -> World {
    let store = Arc::new(MemBillingStore::new());
    let clock = Arc::new(TestClock(Mutex::new(t("2026-11-01T00:00:00Z"))));
    let directory = Arc::new(Directory::default());
    directory.0.lock().unwrap().push(BillableAccount {
        id: ACCOUNT,
        name: "acme".into(),
        mode: Mode::Saas,
        state,
        created_at: t("2026-10-20T00:00:00Z"),
    });
    let billing = Billing::new(BillingDeps {
        ports: BillingPorts {
            store: store.clone(),
            provider: Arc::new(FakeProvider::new(settlement, Some("dev-secret".into()))),
            settings: BillingSettings {
                trial_credit_micros: 0,
                ..BillingSettings::default()
            },
        },
        accounts: directory.clone(),
        clock: clock.clone(),
        ids: Arc::new(Ids(AtomicU64::new(0))),
    });
    World {
        billing,
        store,
        clock,
        directory,
        seq: AtomicU64::new(0),
    }
}

impl World {
    fn at(&self, s: &str) {
        *self.clock.0.lock().unwrap() = t(s);
    }

    fn usage(&self, hour: &str, meter: &str, quantity: f64) {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let tags = json!({"team": "data"}).as_object().unwrap().clone();
        self.store.push_usage(&[UsageLine {
            record_id: Uuid::from_u128(u128::from(seq) + 50_000),
            seq: i64::try_from(seq).unwrap(),
            usage_hour: t(hour),
            account_id: ACCOUNT,
            workspace_id: Some(Uuid::from_u128(3)),
            meter: meter.into(),
            unit: crate::domain::meters::unit_of(meter).unwrap().into(),
            quantity,
            product: Some("lakehouse".into()),
            keys: Map::new(),
            tags,
        }]);
    }
}

// covers("AC-BILL-02")
#[tokio::test]
async fn rating_is_idempotent_and_a_price_change_never_reprices_the_past() {
    let w = world(FakeSettlement::Always, AccountState::Active);
    assert_eq!(w.billing.prices.seed_dev().await.unwrap(), 9);
    w.usage("2026-11-02T10:00:00Z", "compute", 2.0);
    assert_eq!(w.billing.rating.run().await.unwrap(), 1);
    assert_eq!(
        w.billing.rating.run().await.unwrap(),
        0,
        "re-running rates nothing twice"
    );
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
    let v2 = w
        .billing
        .prices
        .create_version(&request, "bill")
        .await
        .unwrap();
    assert_eq!(
        (v2.version, v2.effective_from),
        (2, t("2026-11-10T09:00:00Z"))
    );
    w.usage("2026-11-10T09:00:00Z", "compute", 2.0);
    w.billing.rating.run().await.unwrap();
    let window = (t("2026-11-01T00:00:00Z"), t("2026-12-01T00:00:00Z"));
    w.billing
        .rating
        .rerate(Some(ACCOUNT), window)
        .await
        .unwrap();
    let mut amounts: Vec<i64> = w
        .store
        .all_rated()
        .iter()
        .map(|r| r.amount_micros)
        .collect();
    amounts.sort_unstable();
    assert_eq!(amounts, vec![2_000_000, 6_000_000]);
}

// covers("AC-BILL-03")
#[tokio::test]
async fn an_unpaid_invoice_suspends_at_thirty_days_and_payment_reinstates() {
    let w = world(FakeSettlement::Never, AccountState::Active);
    w.billing.prices.seed_dev().await.unwrap();
    w.usage("2026-11-02T10:00:00Z", "compute", 10.0);
    w.at("2026-12-01T04:00:00Z");
    w.billing.tick().await.drafted.unwrap();
    let invoices = w.billing.invoices.list(Some(ACCOUNT), None).await.unwrap();
    assert_eq!(invoices.len(), 1);
    assert_eq!(invoices[0].status, InvoiceStatus::Draft);
    assert_eq!(invoices[0].total_micros, 10_000_000);
    assert_eq!(
        w.billing.invoices.close().await.unwrap(),
        0,
        "one invoice per cycle"
    );
    w.at("2026-12-04T05:00:00Z");
    assert_eq!(w.billing.invoices.finalize_due().await.unwrap(), 1);
    let id = invoices[0].id;
    let (open, _) = w.billing.invoices.get(id).await.unwrap();
    assert_eq!(open.status, InvoiceStatus::Open);
    let provider_id = open.provider_invoice_id.clone().unwrap();
    w.at("2027-01-17T06:00:00Z");
    let report = w.billing.dunning.run().await.unwrap();
    assert_eq!(report.suspended, 1);
    assert_eq!(w.directory.state(ACCOUNT), AccountState::Suspended);
    assert!(
        w.billing.dunning.run().await.unwrap().reminders == 0,
        "reminders fire once"
    );
    let body = format!(r#"{{"id":"evt_9","type":"invoice.paid","invoice":"{provider_id}"}}"#);
    let outcome = w
        .billing
        .payments
        .webhook(body.as_bytes(), "Fake dev-secret")
        .await
        .unwrap();
    assert_eq!(outcome.as_str(), "applied");
    assert_eq!(w.directory.state(ACCOUNT), AccountState::Active);
    let again = w
        .billing
        .payments
        .webhook(body.as_bytes(), "Fake dev-secret")
        .await
        .unwrap();
    assert_eq!(again.as_str(), "duplicate");
}

#[tokio::test]
async fn credits_draw_down_and_credit_notes_on_paid_invoices_become_credit() {
    let w = world(FakeSettlement::Always, AccountState::Active);
    w.billing.prices.seed_dev().await.unwrap();
    let grant = CreditGrant {
        kind: "promotion",
        amount_micros: 4_000_000,
        starts_at: t("2026-10-01T00:00:00Z"),
        expires_at: t("2027-10-01T00:00:00Z"),
        reason: "welcome",
    };
    w.billing
        .credits
        .grant(ACCOUNT, &grant, "bill")
        .await
        .unwrap();
    w.usage("2026-11-02T10:00:00Z", "compute", 10.0);
    w.at("2026-12-01T04:00:00Z");
    w.billing.tick().await;
    let id = w.billing.invoices.list(Some(ACCOUNT), None).await.unwrap()[0].id;
    let (draft, _) = w.billing.invoices.get(id).await.unwrap();
    assert_eq!(
        (draft.credits_micros, draft.total_micros),
        (4_000_000, 6_000_000)
    );
    let paid = w.billing.invoices.finalize_now(id).await.unwrap();
    assert_eq!(
        paid.status,
        InvoiceStatus::Paid,
        "the fake provider collected it"
    );
    let (_, note) = w
        .billing
        .invoices
        .credit_note(id, 1_000_000, "outage", "bill")
        .await
        .unwrap();
    assert!(note.account_credit_id.is_some());
    let credits = w.billing.credits.list(Some(ACCOUNT)).await.unwrap();
    assert!(credits.iter().any(|c| c.amount_micros == 1_000_000));
    assert!(
        w.billing
            .invoices
            .adjust(id, 5_000_000, "late")
            .await
            .is_err()
    );
}

// covers("AC-BILL-03")
#[tokio::test]
async fn a_budget_alerts_once_per_threshold_crossing() {
    let w = world(FakeSettlement::Always, AccountState::Active);
    w.billing.prices.seed_dev().await.unwrap();
    w.at("2026-11-05T00:00:00Z");
    let draft = BudgetDraft {
        name: "data team".into(),
        scope_kind: "tag".into(),
        scope_value: Some("team=data".into()),
        amount_micros: 10_000_000,
        thresholds: Some(vec![50, 100]),
        hard_cap: true,
    };
    w.billing
        .budgets
        .create(ACCOUNT, &draft, "admin")
        .await
        .unwrap();
    w.usage("2026-11-02T10:00:00Z", "compute", 6.0);
    w.billing.rating.run().await.unwrap();
    assert_eq!(w.billing.budgets.evaluate().await.unwrap(), 1);
    assert_eq!(w.billing.budgets.evaluate().await.unwrap(), 0);
    w.usage("2026-11-03T10:00:00Z", "compute", 6.0);
    w.billing.rating.run().await.unwrap();
    assert_eq!(w.billing.budgets.evaluate().await.unwrap(), 1);
    let status = w.billing.budgets.list(ACCOUNT).await.unwrap();
    assert!(status[0].capped);
    assert_eq!(status[0].spent_micros, 12_000_000);
}

#[tokio::test]
async fn a_finished_trial_suspends_until_a_plan_is_picked() {
    let w = world(FakeSettlement::Always, AccountState::Trial);
    w.billing.prices.seed_dev().await.unwrap();
    w.at("2026-11-15T00:00:00Z");
    w.billing.dunning.run().await.unwrap();
    assert_eq!(w.directory.state(ACCOUNT), AccountState::Trial);
    assert!(
        w.billing
            .prices
            .select_plan(ACCOUNT, "pay_as_you_go", "admin")
            .await
            .is_err(),
        "needs a payment method first"
    );
    w.at("2026-11-20T00:00:00Z");
    let report = w.billing.dunning.run().await.unwrap();
    assert_eq!(report.trials_ended, 1);
    assert_eq!(w.directory.state(ACCOUNT), AccountState::Suspended);
    let session = w
        .billing
        .payments
        .payment_method_session(ACCOUNT)
        .await
        .unwrap();
    assert!(session.attached.is_some());
    let plan = w
        .billing
        .prices
        .select_plan(ACCOUNT, "pay_as_you_go", "admin")
        .await
        .unwrap();
    assert_eq!(plan.effective_from, t("2026-11-20T01:00:00Z"));
    assert_eq!(w.directory.state(ACCOUNT), AccountState::Active);
    let view = w.billing.views.account(ACCOUNT).await.unwrap();
    assert!(view.profile.payment_method.is_some());
}
