//! Which checks read past the authorization store's caches after a tuple
//! change (R-09, data_paths.grant_change).
//!
//! OpenFGA caches check answers and tuple reads for a few seconds and has no
//! consistency tokens, so for a window after this process applies tuples of
//! an account, the checks those tuples can change skip the caches
//! (HIGHER_CONSISTENCY). Only those: a check the change cannot reach keeps
//! the caches. Skipping them is not free: every uncached check that needs
//! `metastore#acting` walks every workspace attached to the metastore
//! (R-15), so a process-wide window made each list after any commit cost
//! one walk per row (21 s for /me and listCatalogs in an account with 520
//! workspaces; journal 2026-12-20).
//!
//! What a changed tuple `subject relation type:id` can reach follows from
//! the model (authz/model.fga; the metastore's tests/freshness_scopes.rs
//! derives the type lists below from authz/model.json):
//! - a concrete user subject (`user:<id>`) is read only by that user's
//!   checks; `user:*`, usersets and objects are read by everyone's;
//! - a leaf object (no other type reads its tuples) reaches checks on itself;
//! - a container (catalog, schema, metastore, workflow) reaches itself and
//!   every type below it;
//! - account and group tuples reach every check;
//! - a workspace's tuples, and its `attached` link to the metastore, reach
//!   checks on the workspace, on workspace objects, and every check made
//!   from that workspace: every other type reads a workspace only through
//!   `acting`, which needs the caller to call from it.
//!
//! A workspace just attached (createWorkspace) is the one exception that
//! keeps the caches: nothing can have been cached for calls from it yet,
//! save the metastore's attached list, and every check from it reads that
//! list only through `metastore#acting`. So the guard re-evaluates that one
//! relation for the caller without caches (Authorizer::refresh), which
//! stores the fresh answer in the check cache, and its checks then use it
//! instead of one walk per row. Only checks that reach `metastore#acting`
//! through a tupleset (`acting from parent`) share that answer: OpenFGA
//! evaluates a relation of the same object (`... and acting` on the
//! metastore itself) inline, without its cache, so checks on the metastore
//! read fresh (one walk each; they are single checks).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::domain::tuple::{ANY_USER, object, user};
use crate::domain::{AuthzKind, RelationTuple, TupleOp};
use crate::ports::Clock;

/// Changes remembered per account; past it every check reads fresh until
/// the window has passed.
const MAX_CHANGES: usize = 512;

/// Types with a `workspace` relation to the workspace they live in.
pub const WORKSPACE_OBJECTS: &[&str] = &[
    "job",
    "workflow",
    "database_instance",
    "compute",
    "serving_endpoint",
    "vector_search_endpoint",
    "dashboard",
    "qa_space",
    "compute_policy",
    "secret_scope",
    "tokens",
];

/// Containers and the types below them (through `parent` / `workflow`).
pub const BELOW: &[(&str, &[&str])] = &[
    (
        "metastore",
        &[
            "catalog",
            "schema",
            "table",
            "volume",
            "function",
            "registered_model",
            "storage_credential",
            "external_location",
            "connection",
            "service_credential",
        ],
    ),
    (
        "catalog",
        &["schema", "table", "volume", "function", "registered_model"],
    ),
    (
        "schema",
        &["table", "volume", "function", "registered_model"],
    ),
    ("workflow", &["job"]),
];

/// Types whose tuples every check may read (usersets and admin scopes).
pub const EVERYWHERE: &[&str] = &["account", "group"];

/// Types no other type reads.
pub const LEAVES: &[&str] = &[
    "user",
    "table",
    "volume",
    "function",
    "registered_model",
    "storage_credential",
    "external_location",
    "connection",
    "service_credential",
    "job",
    "database_instance",
    "compute",
    "serving_endpoint",
    "vector_search_endpoint",
    "dashboard",
    "qa_space",
    "service_principal",
    "compute_policy",
    "secret_scope",
    "tokens",
];

/// How one check may read the authorization store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// No recent change reaches it: caches are fine.
    Cached,
    /// Caches are fine once the plan's refresh tuple was re-evaluated.
    Refreshed,
    /// Skip the caches.
    Fresh,
}

/// Recent tuple changes of each account.
pub struct Freshness {
    clock: Arc<dyn Clock>,
    window: Duration,
    accounts: Mutex<HashMap<Uuid, Recent>>,
}

#[derive(Default)]
struct Recent {
    changes: VecDeque<(DateTime<Utc>, TupleOp)>,
    /// When more than MAX_CHANGES arrived within the window.
    flooded: Option<DateTime<Utc>>,
}

impl Freshness {
    /// Checks a change reaches read fresh for `window` after it.
    pub fn new(clock: Arc<dyn Clock>, window: Duration) -> Self {
        Freshness {
            clock,
            window,
            accounts: Mutex::new(HashMap::new()),
        }
    }

    /// Tuples of `account` were just applied to its store.
    pub fn record(&self, account: Uuid, changes: &[TupleOp]) {
        if changes.is_empty() {
            return;
        }
        let now = self.clock.now();
        let mut accounts = self.accounts.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = accounts.entry(account).or_default();
        recent
            .changes
            .extend(changes.iter().map(|c| (now, c.clone())));
        while recent.changes.len() > MAX_CHANGES {
            recent.changes.pop_front();
            recent.flooded = Some(now);
        }
    }

    /// What the checks of `account` must read fresh now.
    pub fn plan(&self, account: Uuid) -> Plan {
        let since = self.clock.now() - self.window;
        let mut accounts = self.accounts.lock().unwrap_or_else(PoisonError::into_inner);
        accounts.retain(|_, r| {
            while r.changes.front().is_some_and(|(t, _)| *t <= since) {
                r.changes.pop_front();
            }
            r.flooded = r.flooded.filter(|t| *t > since);
            !r.changes.is_empty() || r.flooded.is_some()
        });
        match accounts.get(&account) {
            None => Plan::default(),
            Some(r) => Plan {
                changes: r.changes.iter().map(|(_, c)| c.clone()).collect(),
                everything: r.flooded.is_some(),
            },
        }
    }
}

/// The recent changes of one account, as one guard sees them.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    changes: Vec<TupleOp>,
    everything: bool,
}

impl Plan {
    /// Every check reads fresh (no scoping): what a process-wide window did.
    pub fn everything() -> Self {
        Plan {
            changes: Vec::new(),
            everything: true,
        }
    }

    /// The plan of these changes (tests, and callers that know them).
    pub fn of(changes: Vec<TupleOp>) -> Self {
        Plan {
            changes,
            everything: false,
        }
    }

    /// Whether no recent change exists.
    pub fn is_quiet(&self) -> bool {
        self.changes.is_empty() && !self.everything
    }

    /// How `check` (user, relation, object), made from workspace `calling`,
    /// may read.
    pub fn read(&self, check: &RelationTuple, calling: Uuid) -> Read {
        if self.everything {
            return Read::Fresh;
        }
        let ty = type_of(&check.object);
        if !self.changes.is_empty() && !known(ty) {
            return Read::Fresh;
        }
        self.changes
            .iter()
            .map(|c| self.reach(tuple_of(c), check, ty, calling))
            .max_by_key(|r| rank(*r))
            .unwrap_or(Read::Cached)
    }

    /// The tuple to re-evaluate before `Refreshed` reads of `principal`
    /// calling from `calling`: `metastore:<id> acting` of the caller.
    pub fn refresh(&self, principal: &str, calling: Uuid) -> Option<RelationTuple> {
        let metastore = self.attached(calling)?;
        Some(RelationTuple::new(user(principal), "acting", metastore))
    }

    /// One change's reach on one check.
    fn reach(&self, t: &RelationTuple, check: &RelationTuple, ty: &str, calling: Uuid) -> Read {
        // A concrete user's tuple is read only by that user's checks.
        if t.subject.starts_with("user:") && t.subject != ANY_USER && t.subject != check.subject {
            return Read::Cached;
        }
        if let Some(ws) = workspace_of(t) {
            return self.workspace_reach(ws, check, ty, calling);
        }
        let changed = type_of(&t.object);
        if t.object == check.object || EVERYWHERE.contains(&changed) || !known(changed) {
            return Read::Fresh;
        }
        let below = BELOW.iter().find(|(c, _)| *c == changed).map(|(_, b)| *b);
        if below.is_some_and(|b| b.contains(&ty)) {
            Read::Fresh
        } else {
            Read::Cached
        }
    }

    /// The reach of a change to workspace `ws` (its tuples or its attachment).
    fn workspace_reach(&self, ws: Uuid, check: &RelationTuple, ty: &str, calling: Uuid) -> Read {
        if check.object == object(AuthzKind::Workspace, ws) || WORKSPACE_OBJECTS.contains(&ty) {
            return Read::Fresh;
        }
        if ws != calling {
            return Read::Cached;
        }
        if ty != "metastore" && self.attached(ws).is_some() {
            Read::Refreshed
        } else {
            Read::Fresh
        }
    }

    /// The metastore `ws` was just attached to, when every recent change to
    /// `ws` is a write (a new workspace; nothing about it was removed).
    fn attached(&self, ws: Uuid) -> Option<String> {
        let mine = |c: &&TupleOp| workspace_of(tuple_of(c)) == Some(ws);
        if self
            .changes
            .iter()
            .filter(mine)
            .any(|c| matches!(c, TupleOp::Delete(_)))
        {
            return None;
        }
        self.changes.iter().find_map(|c| match c {
            TupleOp::Write(t) if t.relation == "attached" && workspace_of(t) == Some(ws) => {
                Some(t.object.clone())
            }
            _ => None,
        })
    }
}

fn rank(r: Read) -> u8 {
    match r {
        Read::Cached => 0,
        Read::Refreshed => 1,
        Read::Fresh => 2,
    }
}

fn tuple_of(c: &TupleOp) -> &RelationTuple {
    match c {
        TupleOp::Write(t) | TupleOp::Delete(t) => t,
    }
}

/// `type` of `type:id` (or of `type:id#relation`).
fn type_of(object: &str) -> &str {
    object.split(':').next().unwrap_or_default()
}

/// A type the scopes above know; any other one reads fresh.
fn known(ty: &str) -> bool {
    ty == "workspace"
        || LEAVES.contains(&ty)
        || EVERYWHERE.contains(&ty)
        || BELOW.iter().any(|(c, _)| *c == ty)
}

/// The workspace a change is about: a workspace's own tuple, or its
/// attachment to the metastore.
fn workspace_of(t: &RelationTuple) -> Option<Uuid> {
    let id = if t.relation == "attached" {
        t.subject.strip_prefix("workspace:")?
    } else {
        t.object.strip_prefix("workspace:")?
    };
    Uuid::parse_str(id).ok()
}

#[cfg(test)]
#[path = "freshness_tests.rs"]
mod tests;
