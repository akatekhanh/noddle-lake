//! Account purge (ADR-039; business-spec platform_operations.lifecycle):
//! after its export window a closed account's data and records are deleted
//! in every place the platform can reach, step by step, each step recorded
//! so a failed purge resumes where it stopped, and ends with a verification
//! report. External locations and tables are the customer's and never
//! touched; usage and invoices stay in the platform. The account itself
//! stays as a tombstone (id, name, mode, dates). Pure: no I/O.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::invalid;
use lake_kernel::domain::DomainError;

/// Accounts the dev fixture purge never touches, whatever their name.
pub const PROTECTED_ACCOUNTS: [&str; 3] = ["dev", "acme", "qa-tenant"];

/// The steps, in order. Each is idempotent; the run records the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PurgeStep {
    /// Read-only: closing; credentials deleted.
    Freeze,
    /// Secrets, OLTP databases, managed storage, serving databases.
    DataPlane,
    /// The authorization store, or the account's tuples in a shared one.
    Authz,
    /// Control-plane records in the generated order.
    Records,
    /// Count again; every purged table must be empty.
    Verify,
    /// Verified; the account is a tombstone.
    Done,
}

impl PurgeStep {
    pub const ALL: [PurgeStep; 6] = [
        PurgeStep::Freeze,
        PurgeStep::DataPlane,
        PurgeStep::Authz,
        PurgeStep::Records,
        PurgeStep::Verify,
        PurgeStep::Done,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PurgeStep::Freeze => "freeze",
            PurgeStep::DataPlane => "data_plane",
            PurgeStep::Authz => "authz",
            PurgeStep::Records => "records",
            PurgeStep::Verify => "verify",
            PurgeStep::Done => "done",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        PurgeStep::ALL
            .into_iter()
            .find(|s| s.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a purge step")))
    }

    /// The step after this one (Done stays Done).
    pub fn next(self) -> Self {
        match self {
            PurgeStep::Freeze => PurgeStep::DataPlane,
            PurgeStep::DataPlane => PurgeStep::Authz,
            PurgeStep::Authz => PurgeStep::Records,
            PurgeStep::Records => PurgeStep::Verify,
            PurgeStep::Verify | PurgeStep::Done => PurgeStep::Done,
        }
    }
}

/// Why the account is purged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PurgeOrigin {
    /// Its closure's export window ended.
    Closure,
    /// A dev or test fixture account (dev/purge-accounts.sh, LAKE_DEV_AUTH=1).
    DevFixture,
}

impl PurgeOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            PurgeOrigin::Closure => "closure",
            PurgeOrigin::DevFixture => "dev_fixture",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [PurgeOrigin::Closure, PurgeOrigin::DevFixture]
            .into_iter()
            .find(|o| o.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a purge origin")))
    }
}

/// Managed storage: what was removed and what was left, with the reason.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageReport {
    pub prefixes: Vec<String>,
    pub objects_removed: u64,
    pub left: Vec<String>,
}

/// The data-plane step's record (also what lets it resume).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataPlaneReport {
    /// The deleted-secrets tombstone that destroys the account's data key.
    pub shred_tombstone: Option<i64>,
    /// oltp_provision drop jobs queued, and the databases they drop.
    pub oltp_jobs: Vec<Uuid>,
    pub oltp_databases: Vec<String>,
    /// When the OLTP jobs were queued (an unreachable plane is given up on
    /// after a while, and reported).
    pub oltp_queued_at: Option<DateTime<Utc>>,
    pub storage: StorageReport,
    /// Managed storage handled (deleted, handed to the workspace purge or
    /// reported as left).
    pub storage_done: bool,
    /// Every workspace purge answered (done or unavailable).
    pub serving_done: bool,
    /// Serving databases and anything else a data plane must remove, with
    /// the reason it was not.
    pub left: Vec<String>,
}

/// The authorization step's record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthzReport {
    pub store: Option<String>,
    /// Another account (or the bootstrap) uses the store: only this
    /// account's tuples were deleted.
    pub shared: bool,
    pub tuples_deleted: u64,
    pub store_deleted: bool,
}

/// Counts before and after, and each step's record: written to the
/// platform audit when the purge is verified.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeReport {
    pub workspaces: Vec<Uuid>,
    /// Rows per purged table at the start.
    pub before: BTreeMap<String, i64>,
    /// Rows per table deleted by the records step.
    pub deleted: BTreeMap<String, u64>,
    /// Rows per purged table at the verification (all zero when verified).
    pub after: BTreeMap<String, i64>,
    /// Rows of the retained tenant tables (RETAINED), kept on purpose.
    pub retained: BTreeMap<String, i64>,
    /// Key columns set to NULL first to break foreign-key cycles.
    pub detached: Vec<String>,
    pub data_plane: DataPlaneReport,
    pub authz: AuthzReport,
}

/// One account's purge: where it is and what it did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PurgeRun {
    pub account_id: Uuid,
    pub account_name: String,
    pub mode: String,
    pub origin: PurgeOrigin,
    pub step: PurgeStep,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    /// The last failure, cleared when a step completes.
    pub last_error: Option<String>,
    pub report: PurgeReport,
}

impl PurgeRun {
    pub fn start(account: (Uuid, &str, &str), origin: PurgeOrigin, now: DateTime<Utc>) -> PurgeRun {
        PurgeRun {
            account_id: account.0,
            account_name: account.1.to_string(),
            mode: account.2.to_string(),
            origin,
            step: PurgeStep::Freeze,
            started_at: now,
            updated_at: now,
            finished_at: None,
            last_error: None,
            report: PurgeReport::default(),
        }
    }

    /// The current step is done: move to the next one.
    pub fn advance(&mut self, now: DateTime<Utc>) {
        self.step = self.step.next();
        self.last_error = None;
        self.updated_at = now;
        if self.step == PurgeStep::Done {
            self.finished_at = Some(now);
        }
    }

    pub fn fail(&mut self, error: String, now: DateTime<Utc>) {
        self.last_error = Some(error);
        self.updated_at = now;
    }
}

/// Whether `name` is an account the dev and e2e suites create (web/e2e:
/// `<aq|pb|pc|pe|ph|ps>-<desktop|mobile>-<base36 stamp>`; the metastore
/// review tests: `review-outbox-<10 hex>`). Only these may be purged
/// without a closure, and never a PROTECTED_ACCOUNTS one.
pub fn is_dev_fixture(name: &str) -> bool {
    if PROTECTED_ACCOUNTS.contains(&name) {
        return false;
    }
    if let Some(hex) = name.strip_prefix("review-outbox-") {
        return hex.len() == 10 && hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
    }
    let mut parts = name.splitn(3, '-');
    let (Some(prefix), Some(project), Some(stamp)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    ["aq", "pb", "pc", "pe", "ph", "ps"].contains(&prefix)
        && ["desktop", "mobile"].contains(&project)
        && !stamp.is_empty()
        && stamp
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Managed storage the purge may delete and what it must leave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefixChoice {
    pub delete: Vec<String>,
    /// (prefix, reason)
    pub left: Vec<(String, &'static str)>,
}

fn as_prefix(location: &str) -> String {
    format!("{}/", location.trim().trim_end_matches('/'))
}

fn overlaps(a: &str, b: &str) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// Whether `key` (after `s3://<bucket>/`) is in a managed layout of this
/// account: `accounts/<account>/...`, a legacy catalog root
/// `metastore/<uuid>/...`, or `oltp-backups/<workspace>/...` of one of its
/// workspaces.
fn in_managed_layout(key: &str, account: Uuid, workspaces: &[Uuid]) -> bool {
    let segments: Vec<&str> = key.trim_end_matches('/').split('/').collect();
    if segments.len() < 2 || segments.iter().any(|s| s.is_empty() || *s == "..") {
        return false;
    }
    let id = Uuid::parse_str(segments[1]).ok();
    match segments[0] {
        "accounts" => id == Some(account),
        "metastore" => id.is_some(),
        "oltp-backups" => id.is_some_and(|w| workspaces.contains(&w)),
        _ => false,
    }
}

/// The managed prefixes to delete among `candidates` (catalog roots,
/// managed table, volume and model locations, recorded orphans, the
/// account's own prefix): only in the managed bucket, only in a managed
/// layout, never overlapping an external location (either way), nested
/// ones collapsed into their parent.
pub fn managed_prefixes(
    bucket: &str,
    owner: (Uuid, &[Uuid]),
    candidates: &[String],
    external: &[String],
) -> PrefixChoice {
    let root = format!("s3://{bucket}/");
    let external: Vec<String> = external.iter().map(|e| as_prefix(e)).collect();
    let mut keep: Vec<String> = Vec::new();
    let mut out = PrefixChoice::default();
    for c in candidates {
        let prefix = as_prefix(c);
        let Some(key) = prefix.strip_prefix(&root) else {
            out.left.push((prefix, "not in the managed bucket"));
            continue;
        };
        if !in_managed_layout(key, owner.0, owner.1) {
            out.left.push((prefix, "outside the managed layout"));
        } else if external.iter().any(|e| overlaps(&prefix, e)) {
            out.left.push((prefix, "overlaps an external location"));
        } else {
            keep.push(prefix);
        }
    }
    keep.sort();
    keep.dedup();
    for p in keep {
        if !out.delete.iter().any(|kept| p.starts_with(kept.as_str())) {
            out.delete.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_765_000_000, 0).unwrap()
    }

    #[test]
    fn steps_run_in_order_and_parse_back() {
        let mut run = PurgeRun::start(
            (Uuid::from_u128(1), "a", "saas"),
            PurgeOrigin::Closure,
            now(),
        );
        let mut seen = vec![run.step];
        while run.step != PurgeStep::Done {
            run.advance(now());
            seen.push(run.step);
        }
        assert_eq!(seen, PurgeStep::ALL);
        assert_eq!(run.finished_at, Some(now()));
        for s in PurgeStep::ALL {
            assert_eq!(PurgeStep::parse(s.as_str()).unwrap(), s);
        }
        assert!(PurgeStep::parse("x").is_err());
    }

    #[test]
    fn fixture_names_are_recognised_and_nothing_else() {
        for name in [
            "aq-desktop-mxjh0x78",
            "pb-mobile-mxjtty2r",
            "ps-desktop-mxjh5fln",
            "review-outbox-01d9ed6496",
        ] {
            assert!(is_dev_fixture(name), "{name}");
        }
        for name in [
            "dev",
            "acme",
            "qa-tenant",
            "aq-tablet-1",
            "aq-desktop-",
            "aq-desktop-UP",
            "xx-desktop-abc",
            "review-outbox-01d9ed649",
            "review-outbox-01D9ED6496",
            "customer-desktop-abc",
        ] {
            assert!(!is_dev_fixture(name), "{name}");
        }
    }

    #[test]
    fn only_managed_prefixes_of_the_account_are_deleted() {
        let account = Uuid::from_u128(7);
        let ws = Uuid::from_u128(8);
        let other_ws = Uuid::from_u128(9);
        let catalog = Uuid::from_u128(10);
        let candidates = [
            format!("s3://lake/accounts/{account}"),
            format!("s3://lake/accounts/{account}/catalogs/{catalog}/s/t/"),
            format!("s3://lake/metastore/{catalog}/"),
            format!("s3://lake/metastore/{catalog}/schema/table"),
            format!("s3://lake/oltp-backups/{ws}/"),
            format!("s3://lake/oltp-backups/{other_ws}/"),
            format!("s3://lake/accounts/{}/", Uuid::from_u128(99)),
            "s3://lake/metastore/".to_string(),
            "s3://lake/".to_string(),
            "s3://customer/data/".to_string(),
            format!("s3://lake/metastore/{}/ext/", Uuid::from_u128(11)),
        ];
        let external = [format!("s3://lake/metastore/{}/ext", Uuid::from_u128(11))];
        let got = managed_prefixes("lake", (account, &[ws]), &candidates, &external);
        assert_eq!(
            got.delete,
            vec![
                format!("s3://lake/accounts/{account}/"),
                format!("s3://lake/metastore/{catalog}/"),
                format!("s3://lake/oltp-backups/{ws}/"),
            ]
        );
        let reasons: Vec<&str> = got.left.iter().map(|(_, r)| *r).collect();
        assert_eq!(
            reasons,
            vec![
                "outside the managed layout",
                "outside the managed layout",
                "outside the managed layout",
                "outside the managed layout",
                "not in the managed bucket",
                "overlaps an external location",
            ]
        );
    }
}
