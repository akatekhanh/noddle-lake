//! Budget hard caps on compute starts (business-spec
//! platform_operations.billing): a hard cap is reached when the cycle's
//! rated amount in its scope reaches the budget amount. From then until the
//! next cycle, or until the budget is raised, its hard cap turned off or it
//! is deleted, starting a stopped managed compute or SQL warehouse in that
//! scope is RESOURCE_EXHAUSTED naming the budget. Running work, each
//! workspace's default compute and stored data are untouched.
//!
//! The rated amount is evaluated where it changes - by the billing pass
//! after each rating run, and when a budget is written - and kept on the
//! budget as `capped_cycle`, so a start only reads the account's budgets.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::budgets::{Budget, BudgetScope};

/// A start about to happen: a stopped managed compute or SQL warehouse
/// moving to starting, explicitly or by auto-start.
#[derive(Clone, Copy, Debug)]
pub struct ComputeStart<'a> {
    pub workspace_id: Uuid,
    /// The compute's custom tags (key = value).
    pub tags: &'a BTreeMap<String, String>,
    /// A workspace's default compute is never refused.
    pub default_compute: bool,
}

impl BudgetScope {
    /// Whether a start of this compute falls in the scope. A tag budget's
    /// scope is the computes carrying that tag.
    pub fn covers(&self, start: &ComputeStart<'_>) -> bool {
        match self {
            BudgetScope::Account => true,
            BudgetScope::Workspace(id) => *id == start.workspace_id,
            BudgetScope::Tag { key, value } => start.tags.get(key) == Some(value),
        }
    }
}

impl Budget {
    /// Whether this budget's hard cap is reached in the cycle starting at
    /// `cycle`. A changed budget (raised, uncapped) starts uncapped until
    /// its spend is evaluated again.
    pub fn cap_in_force(&self, cycle: DateTime<Utc>) -> bool {
        self.hard_cap && self.capped_cycle == Some(cycle)
    }
}

/// The budget whose reached hard cap refuses `start` in the cycle starting
/// at `cycle`, if any; among several, the first by name, so the answer is
/// stable.
pub fn refusing_cap<'a>(
    budgets: &'a [Budget],
    start: &ComputeStart<'_>,
    cycle: DateTime<Utc>,
) -> Option<&'a Budget> {
    if start.default_compute {
        return None;
    }
    budgets
        .iter()
        .filter(|b| b.cap_in_force(cycle) && b.scope.covers(start))
        .min_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)))
}

/// The RESOURCE_EXHAUSTED message of a start refused by `budget`.
pub fn refusal(budget: &Budget) -> String {
    format!(
        "RESOURCE_EXHAUSTED: budget {:?} reached its hard cap this month; starting a stopped compute in its scope is refused until the next cycle, or until the budget is raised, its hard cap turned off or it is deleted.",
        budget.name
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::budgets::BudgetDraft;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    const CYCLE: &str = "2026-12-01T00:00:00Z";

    fn budget(n: u128, name: &str, kind: &str, value: Option<&str>, hard_cap: bool) -> Budget {
        let draft = BudgetDraft {
            name: name.into(),
            scope_kind: kind.into(),
            scope_value: value.map(String::from),
            amount_micros: 10_000_000,
            thresholds: None,
            hard_cap,
        };
        let ids = (Uuid::from_u128(n), Uuid::from_u128(99));
        let mut b = Budget::new(ids, &draft, "admin", t("2026-12-02T00:00:00Z")).unwrap();
        b.capped_cycle = Some(t(CYCLE));
        b
    }

    fn start<'a>(ws: u128, tags: &'a BTreeMap<String, String>) -> ComputeStart<'a> {
        ComputeStart {
            workspace_id: Uuid::from_u128(ws),
            tags,
            default_compute: false,
        }
    }

    #[test]
    fn a_reached_cap_refuses_starts_in_its_scope_only() {
        let none = BTreeMap::new();
        let team: BTreeMap<String, String> = [("team".to_string(), "data".to_string())].into();
        let ws = Uuid::from_u128(7).to_string();
        let budgets = vec![
            budget(1, "ws", "workspace", Some(&ws), true),
            budget(2, "tag", "tag", Some("team=data"), true),
        ];
        let cycle = t(CYCLE);
        assert_eq!(
            refusing_cap(&budgets, &start(7, &none), cycle)
                .unwrap()
                .name,
            "ws"
        );
        assert!(refusing_cap(&budgets, &start(8, &none), cycle).is_none());
        assert_eq!(
            refusing_cap(&budgets, &start(8, &team), cycle)
                .unwrap()
                .name,
            "tag"
        );
        let account = vec![budget(3, "acct", "account", None, true)];
        assert!(refusing_cap(&account, &start(8, &none), cycle).is_some());
    }

    #[test]
    fn default_computes_next_cycles_and_soft_budgets_are_never_refused() {
        let none = BTreeMap::new();
        let capped = vec![budget(1, "acct", "account", None, true)];
        let mut default = start(1, &none);
        default.default_compute = true;
        assert!(refusing_cap(&capped, &default, t(CYCLE)).is_none());
        assert!(refusing_cap(&capped, &start(1, &none), t("2027-01-01T00:00:00Z")).is_none());
        let soft = vec![budget(2, "soft", "account", None, false)];
        assert!(refusing_cap(&soft, &start(1, &none), t(CYCLE)).is_none());
    }

    #[test]
    fn a_changed_budget_is_uncapped_and_the_message_names_it() {
        let none = BTreeMap::new();
        let mut b = budget(1, "Team data", "account", None, true);
        let raised = BudgetDraft {
            name: "Team data".into(),
            scope_kind: "account".into(),
            amount_micros: 20_000_000,
            hard_cap: true,
            ..BudgetDraft::default()
        };
        b.apply(&raised, t("2026-12-03T00:00:00Z")).unwrap();
        let budgets = vec![b];
        assert!(refusing_cap(&budgets, &start(1, &none), t(CYCLE)).is_none());
        let msg = refusal(&budgets[0]);
        assert!(
            msg.starts_with("RESOURCE_EXHAUSTED: budget \"Team data\""),
            "{msg}"
        );
    }
}
