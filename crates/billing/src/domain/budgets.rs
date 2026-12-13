//! Budgets (platform_operations.billing): an account admin sets a monthly
//! amount on the account, a workspace or a tag, with alert thresholds. An
//! alert fires once per threshold crossing in a cycle (AC-BILL-03); a
//! hard cap marks the scope capped once the amount is reached, and
//! domain::caps refuses compute starts in it.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// Most thresholds per budget.
pub const MAX_THRESHOLDS: usize = 10;
/// Thresholds when none are given (percent of the amount).
pub const DEFAULT_THRESHOLDS: [u32; 3] = [50, 80, 100];

/// What a budget measures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BudgetScope {
    Account,
    Workspace(Uuid),
    /// Usage whose custom tags have `key` = `value`.
    Tag {
        key: String,
        value: String,
    },
}

impl BudgetScope {
    /// The scope of `kind` (account, workspace, tag) and its value (a
    /// workspace id, `key=value`).
    pub fn parse(kind: &str, value: Option<&str>) -> Result<Self, DomainError> {
        let value = value.map(str::trim).filter(|v| !v.is_empty());
        match (kind.trim(), value) {
            ("account", None) => Ok(BudgetScope::Account),
            ("workspace", Some(v)) => Uuid::parse_str(v)
                .map(BudgetScope::Workspace)
                .map_err(|_| invalid("a workspace budget's scope_value is the workspace id")),
            ("tag", Some(v)) => {
                let (key, val) = v
                    .split_once('=')
                    .ok_or_else(|| invalid("a tag budget's scope_value is key=value"))?;
                Ok(BudgetScope::Tag {
                    key: bounded_text("tag key", key, 1, 64)?,
                    value: bounded_text("tag value", val, 0, 256)?,
                })
            }
            ("account", Some(_)) => Err(invalid("an account budget takes no scope_value")),
            (other, _) => Err(invalid(format!(
                "scope must be account, workspace (with its id) or tag (with key=value), got {other:?}"
            ))),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            BudgetScope::Account => "account",
            BudgetScope::Workspace(_) => "workspace",
            BudgetScope::Tag { .. } => "tag",
        }
    }

    pub fn value(&self) -> Option<String> {
        match self {
            BudgetScope::Account => None,
            BudgetScope::Workspace(id) => Some(id.to_string()),
            BudgetScope::Tag { key, value } => Some(format!("{key}={value}")),
        }
    }
}

/// One budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    pub id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub scope: BudgetScope,
    /// Per monthly cycle.
    pub amount_micros: i64,
    /// Percent of the amount, ascending.
    pub thresholds: Vec<u32>,
    pub hard_cap: bool,
    /// Bumped by every change, so a changed budget alerts afresh.
    pub revision: i32,
    /// The cycle (its start) in which the hard cap was reached.
    pub capped_cycle: Option<DateTime<Utc>>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A budget as an account admin writes it.
#[derive(Clone, Debug, Default)]
pub struct BudgetDraft {
    pub name: String,
    pub scope_kind: String,
    pub scope_value: Option<String>,
    pub amount_micros: i64,
    pub thresholds: Option<Vec<u32>>,
    pub hard_cap: bool,
}

fn thresholds(raw: Option<&[u32]>) -> Result<Vec<u32>, DomainError> {
    let mut out: Vec<u32> = raw.map_or_else(|| DEFAULT_THRESHOLDS.to_vec(), <[u32]>::to_vec);
    out.sort_unstable();
    out.dedup();
    if out.is_empty() || out.len() > MAX_THRESHOLDS || out.iter().any(|t| !(1..=200).contains(t)) {
        return Err(invalid(format!(
            "a budget has 1 to {MAX_THRESHOLDS} thresholds, each 1 to 200 percent"
        )));
    }
    Ok(out)
}

impl Budget {
    pub fn new(
        (id, account_id): (Uuid, Uuid),
        draft: &BudgetDraft,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let mut b = Budget {
            id,
            account_id,
            name: String::new(),
            scope: BudgetScope::Account,
            amount_micros: 0,
            thresholds: Vec::new(),
            hard_cap: false,
            revision: 0,
            capped_cycle: None,
            created_by: by.to_string(),
            created_at: now,
            updated_at: now,
        };
        b.apply(draft, now)?;
        Ok(b)
    }

    /// Replace the budget's settings with `draft`; alerts start afresh.
    pub fn apply(&mut self, draft: &BudgetDraft, now: DateTime<Utc>) -> Result<(), DomainError> {
        if draft.amount_micros <= 0 {
            return Err(invalid("a budget amount must be positive"));
        }
        self.name = bounded_text("name", &draft.name, 1, 100)?;
        self.scope = BudgetScope::parse(&draft.scope_kind, draft.scope_value.as_deref())?;
        self.amount_micros = draft.amount_micros;
        self.thresholds = thresholds(draft.thresholds.as_deref())?;
        self.hard_cap = draft.hard_cap;
        self.revision += 1;
        self.capped_cycle = None;
        self.updated_at = now;
        Ok(())
    }

    /// Thresholds reached by `spent`.
    pub fn crossed(&self, spent: i64) -> Vec<u32> {
        let spent = i128::from(spent) * 100;
        self.thresholds
            .iter()
            .copied()
            .filter(|t| spent >= i128::from(*t) * i128::from(self.amount_micros))
            .collect()
    }

    /// Whether a hard cap is reached by `spent`.
    pub fn cap_reached(&self, spent: i64) -> bool {
        self.hard_cap && spent >= self.amount_micros
    }

    /// The key of the alert for `threshold` in the cycle starting at
    /// `cycle`: one alert per crossing, per revision.
    pub fn alert_key(&self, cycle: DateTime<Utc>, threshold: u32) -> String {
        format!(
            "budget:{}:{}:{}:{threshold}",
            self.id,
            self.revision,
            cycle.format("%Y%m")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn draft(scope: &str, value: Option<&str>) -> BudgetDraft {
        BudgetDraft {
            name: "team".into(),
            scope_kind: scope.into(),
            scope_value: value.map(String::from),
            amount_micros: 100_000_000,
            thresholds: None,
            hard_cap: true,
        }
    }

    // covers("AC-BILL-03")
    #[test]
    fn thresholds_cross_by_percent_and_keys_change_with_each_revision() {
        let now = t("2026-12-12T00:00:00Z");
        let ids = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut b = Budget::new(ids, &draft("account", None), "admin", now).unwrap();
        assert_eq!(b.crossed(49_000_000), Vec::<u32>::new());
        assert_eq!(b.crossed(80_000_000), vec![50, 80]);
        assert!(!b.cap_reached(99_999_999) && b.cap_reached(100_000_000));
        let cycle = t("2026-12-01T00:00:00Z");
        let first = b.alert_key(cycle, 50);
        assert_eq!(first, b.alert_key(cycle, 50), "same crossing, same key");
        b.apply(&draft("tag", Some("team=data")), now).unwrap();
        assert_ne!(first, b.alert_key(cycle, 50));
        assert_eq!(b.scope.value().as_deref(), Some("team=data"));
    }

    #[test]
    fn scopes_and_thresholds_are_checked() {
        let now = t("2026-12-12T00:00:00Z");
        let ids = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert!(Budget::new(ids, &draft("workspace", Some("nope")), "a", now).is_err());
        assert!(Budget::new(ids, &draft("tag", Some("novalue")), "a", now).is_err());
        assert!(Budget::new(ids, &draft("account", Some("x")), "a", now).is_err());
        let mut d = draft("account", None);
        d.thresholds = Some(vec![0]);
        assert!(Budget::new(ids, &d, "a", now).is_err());
        d.thresholds = Some(vec![90, 10, 90]);
        assert_eq!(
            Budget::new(ids, &d, "a", now).unwrap().thresholds,
            vec![10, 90]
        );
    }
}
