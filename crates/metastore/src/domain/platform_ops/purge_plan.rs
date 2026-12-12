//! The order an account purge deletes control-plane records in (ADR-039).
//!
//! The order is generated from the foreign-key graph, never written by hand,
//! so a tenant table added later is purged without anyone remembering it,
//! and a table the purge cannot reach stops the plan instead of being left
//! behind. Children go before the parents they block (NO ACTION / RESTRICT
//! keys); cascading and SET NULL keys impose no order. A cycle of blocking
//! keys is broken by first setting one nullable key column of the cycle to
//! NULL ("detach"). Pure: the adapter reads the catalog, this decides.

use std::collections::{BTreeMap, BTreeSet};

/// Tenant tables the purge keeps, and why. Each must exist; nothing may
/// block on them.
pub const RETAINED: [(&str, &str); 1] = [(
    "secret_namespace_deletions",
    "the data planes' deleted-secrets channel (ids only): every gateway, \
     also one restarted or restored later, must still see the account's \
     tombstones to remove its values and destroy its data key",
)];

/// Deleted first, at the freeze, so no credential outlives the records.
pub const CREDENTIALS: [&str; 2] = ["personal_access_tokens", "sp_secrets"];

/// One table of schema public with an account_id or workspace_id column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TenantTable {
    pub name: String,
    pub has_account_id: bool,
    pub has_workspace_id: bool,
    /// Forced row-level security, SELECT/UPDATE/DELETE for lake_purger and
    /// its account policy (migration account_purge, lake_purger_cover()).
    pub purger_covered: bool,
}

/// What deleting a referenced row does to the referencing rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDelete {
    /// NO ACTION, RESTRICT or SET DEFAULT: the referencing rows must go first.
    Blocks,
    Cascades,
    SetsNull,
}

/// A foreign key whose referenced table is a tenant table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub child: String,
    pub columns: Vec<String>,
    pub parent: String,
    /// Every column of the key is nullable.
    pub nullable: bool,
    pub on_delete: OnDelete,
}

/// Set these key columns to NULL before deleting anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detach {
    pub table: String,
    pub columns: Vec<String>,
}

/// The generated purge order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PurgePlan {
    pub detach: Vec<Detach>,
    /// Tables in deletion order.
    pub order: Vec<String>,
    /// Tenant tables kept (RETAINED).
    pub retained: Vec<String>,
}

/// Why no plan can be made; the purge stops before deleting anything.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("table {0} has workspace_id but no account_id: the purge cannot select its rows")]
    NoAccountColumn(String),
    #[error(
        "table {0} is not covered for lake_purger (forced RLS, grants, account policy): run lake_purger_cover() in its migration"
    )]
    NotCovered(String),
    #[error("retained table {0} does not exist")]
    UnknownRetained(String),
    #[error("{child} blocks the deletion of {parent}, but {child} is not purged")]
    BlockedByKept { child: String, parent: String },
    #[error("the foreign keys among {0:?} form a cycle with no nullable key")]
    Cycle(Vec<String>),
}

fn retained(name: &str) -> bool {
    RETAINED.iter().any(|(t, _)| *t == name)
}

fn check_tables(tables: &[TenantTable]) -> Result<(), PlanError> {
    for t in tables {
        if !t.has_account_id {
            return Err(PlanError::NoAccountColumn(t.name.clone()));
        }
        if !t.purger_covered && !retained(&t.name) {
            return Err(PlanError::NotCovered(t.name.clone()));
        }
    }
    for (name, _) in RETAINED {
        if !tables.iter().any(|t| t.name == name) {
            return Err(PlanError::UnknownRetained(name.to_string()));
        }
    }
    Ok(())
}

/// Blocking keys between purged tables; a kept table blocking a purged one
/// is an error.
fn blocking<'a>(
    purged: &BTreeSet<String>,
    keys: &'a [ForeignKey],
) -> Result<Vec<&'a ForeignKey>, PlanError> {
    let mut edges = Vec::new();
    for k in keys {
        if k.on_delete != OnDelete::Blocks || k.child == k.parent || !purged.contains(&k.parent) {
            continue;
        }
        if !purged.contains(&k.child) {
            return Err(PlanError::BlockedByKept {
                child: k.child.clone(),
                parent: k.parent.clone(),
            });
        }
        edges.push(k);
    }
    Ok(edges)
}

/// Whether `from` reaches `to` over `edges` (child -> parent).
fn reaches(edges: &[&ForeignKey], from: &str, to: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from.to_string()];
    while let Some(node) = stack.pop() {
        if node == to {
            return true;
        }
        if !seen.insert(node.clone()) {
            continue;
        }
        for e in edges.iter().filter(|e| e.child == node) {
            stack.push(e.parent.clone());
        }
    }
    false
}

/// The nullable key to detach to break a cycle among `left`: the first (by
/// child, columns) whose parent reaches its child again.
fn cycle_breaker(edges: &[&ForeignKey], left: &BTreeSet<String>) -> Option<usize> {
    let mut candidates: Vec<(usize, &ForeignKey)> = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.nullable && left.contains(&e.child) && left.contains(&e.parent))
        .map(|(i, e)| (i, *e))
        .collect();
    candidates.sort_by(|a, b| (&a.1.child, &a.1.columns).cmp(&(&b.1.child, &b.1.columns)));
    candidates
        .into_iter()
        .find(|(_, e)| reaches(edges, &e.parent, &e.child))
        .map(|(i, _)| i)
}

/// The next table whose blockers are all deleted: credentials first, then
/// by name.
fn next_ready(left: &BTreeSet<String>, edges: &[&ForeignKey]) -> Option<String> {
    let ready = |t: &String| {
        !edges
            .iter()
            .any(|e| e.parent == *t && left.contains(&e.child))
    };
    CREDENTIALS
        .iter()
        .map(|c| c.to_string())
        .find(|c| left.contains(c) && ready(c))
        .or_else(|| left.iter().find(|t| ready(t)).cloned())
}

/// The purge plan for `tables` (every table of schema public with an
/// account_id or workspace_id column) and the foreign keys into them.
pub fn plan(tables: &[TenantTable], keys: &[ForeignKey]) -> Result<PurgePlan, PlanError> {
    check_tables(tables)?;
    let purged: BTreeSet<String> = tables
        .iter()
        .filter(|t| !retained(&t.name))
        .map(|t| t.name.clone())
        .collect();
    let mut edges = blocking(&purged, keys)?;
    let mut left = purged;
    let mut out = PurgePlan {
        retained: RETAINED.iter().map(|(t, _)| t.to_string()).collect(),
        ..PurgePlan::default()
    };
    while !left.is_empty() {
        if let Some(table) = next_ready(&left, &edges) {
            left.remove(&table);
            out.order.push(table);
            continue;
        }
        let Some(i) = cycle_breaker(&edges, &left) else {
            return Err(PlanError::Cycle(left.into_iter().collect()));
        };
        let broken = edges.remove(i);
        out.detach.push(Detach {
            table: broken.child.clone(),
            columns: broken.columns.clone(),
        });
    }
    Ok(out)
}

/// Row counts by table that are not zero (the verification's leftovers).
pub fn leftovers(after: &BTreeMap<String, i64>) -> Vec<(String, i64)> {
    after
        .iter()
        .filter(|(_, n)| **n != 0)
        .map(|(t, n)| (t.clone(), *n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> TenantTable {
        TenantTable {
            name: name.into(),
            has_account_id: true,
            has_workspace_id: false,
            purger_covered: true,
        }
    }

    fn key(child: &str, parent: &str, on_delete: OnDelete, nullable: bool) -> ForeignKey {
        ForeignKey {
            child: child.into(),
            columns: vec![format!("{parent}_id")],
            parent: parent.into(),
            nullable,
            on_delete,
        }
    }

    fn tables(names: &[&str]) -> Vec<TenantTable> {
        let mut all: Vec<TenantTable> = names.iter().map(|n| table(n)).collect();
        all.push(table("secret_namespace_deletions"));
        all
    }

    fn position(plan: &PurgePlan, t: &str) -> usize {
        plan.order.iter().position(|o| o == t).unwrap()
    }

    #[test]
    fn children_go_before_the_parents_they_block() {
        let keys = [
            key("tables", "schemas", OnDelete::Blocks, false),
            key("schemas", "catalogs", OnDelete::Blocks, false),
            key("bindings", "catalogs", OnDelete::Cascades, false),
        ];
        let p = plan(
            &tables(&["catalogs", "schemas", "tables", "bindings"]),
            &keys,
        )
        .unwrap();
        assert!(position(&p, "tables") < position(&p, "schemas"));
        assert!(position(&p, "schemas") < position(&p, "catalogs"));
        assert_eq!(p.order.len(), 4);
        assert!(p.detach.is_empty());
        assert_eq!(p.retained, vec!["secret_namespace_deletions"]);
    }

    #[test]
    fn credentials_come_first() {
        let p = plan(
            &tables(&["a", "personal_access_tokens", "sp_secrets", "z"]),
            &[],
        )
        .unwrap();
        assert_eq!(p.order[..2], ["personal_access_tokens", "sp_secrets"]);
    }

    #[test]
    fn a_cycle_is_broken_at_a_nullable_key() {
        let keys = [
            key("catalogs", "uc_objects", OnDelete::Blocks, true),
            key("uc_objects", "schemas", OnDelete::Blocks, true),
            key("schemas", "catalogs", OnDelete::Blocks, false),
        ];
        let p = plan(&tables(&["catalogs", "schemas", "uc_objects"]), &keys).unwrap();
        assert_eq!(
            p.detach,
            vec![Detach {
                table: "catalogs".into(),
                columns: vec!["uc_objects_id".into()]
            }]
        );
        assert!(position(&p, "uc_objects") < position(&p, "schemas"));
        assert!(position(&p, "schemas") < position(&p, "catalogs"));
    }

    #[test]
    fn a_cycle_without_a_nullable_key_stops_the_plan() {
        let keys = [
            key("a", "b", OnDelete::Blocks, false),
            key("b", "a", OnDelete::Blocks, false),
        ];
        assert!(matches!(
            plan(&tables(&["a", "b"]), &keys),
            Err(PlanError::Cycle(_))
        ));
    }

    #[test]
    fn an_uncovered_table_stops_the_plan() {
        let mut all = tables(&["a"]);
        all.push(TenantTable {
            purger_covered: false,
            ..table("new_table")
        });
        assert_eq!(
            plan(&all, &[]),
            Err(PlanError::NotCovered("new_table".into()))
        );
        let mut all = tables(&["a"]);
        all.push(TenantTable {
            has_account_id: false,
            has_workspace_id: true,
            ..table("ws_only")
        });
        assert_eq!(
            plan(&all, &[]),
            Err(PlanError::NoAccountColumn("ws_only".into()))
        );
    }

    #[test]
    fn a_kept_table_may_not_block_a_purged_one() {
        let keys = [key(
            "secret_namespace_deletions",
            "a",
            OnDelete::Blocks,
            false,
        )];
        assert!(matches!(
            plan(&tables(&["a"]), &keys),
            Err(PlanError::BlockedByKept { .. })
        ));
        assert_eq!(
            plan(&[table("a")], &[]),
            Err(PlanError::UnknownRetained(
                "secret_namespace_deletions".into()
            ))
        );
    }

    #[test]
    fn self_references_and_outside_parents_impose_nothing() {
        let keys = [
            key("runs", "runs", OnDelete::Blocks, true),
            key("runs", "accounts", OnDelete::Blocks, false),
        ];
        let p = plan(&tables(&["runs"]), &keys).unwrap();
        assert_eq!(p.order, vec!["runs"]);
    }

    #[test]
    fn leftovers_are_the_non_zero_counts() {
        let after = BTreeMap::from([("a".to_string(), 0), ("b".to_string(), 2)]);
        assert_eq!(leftovers(&after), vec![("b".to_string(), 2)]);
    }
}
