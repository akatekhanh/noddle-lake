//! Serving databases left behind by workspaces that no longer exist (an
//! account purge before ADR-039's workspace_purge jobs, or a lost job):
//! which `ws_<hex>` databases and `ws_<hex>_ro` readers have no live
//! workspace. Pure; `lake-clickhouse-reconcile --orphans` lists them and,
//! only with `--drop`, drops them.

use super::serving::WorkspaceDatabase;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// One workspace's leftovers in the serving engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Orphan {
    pub workspace_id: Uuid,
    pub names: WorkspaceDatabase,
    pub has_database: bool,
    pub has_reader: bool,
}

/// What a sweep found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrphanSweep {
    /// Workspaces with a database or a reader and no live workspace, by id.
    pub orphans: Vec<Orphan>,
    /// Workspace databases or readers that belong to a live workspace.
    pub kept: usize,
}

impl OrphanSweep {
    /// Why dropping must not go ahead: an empty live list, or one that
    /// matches none of the serving engine's workspaces (most likely the
    /// list of another metastore).
    pub fn drop_refusal(&self, live: &BTreeSet<Uuid>) -> Option<String> {
        if live.is_empty() {
            return Some("the live workspace list is empty".into());
        }
        if self.kept == 0 && !self.orphans.is_empty() {
            return Some(
                "the live workspace list matches no serving database: is it the list of every metastore sharing this ClickHouse?"
                    .into(),
            );
        }
        None
    }
}

/// The workspace of `ws_<32 lower-case hex>` (with `suffix` after it),
/// or None for any other name.
fn workspace_of(name: &str, suffix: &str) -> Option<Uuid> {
    let hex = name.strip_prefix("ws_")?.strip_suffix(suffix)?;
    let ok = hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    ok.then(|| Uuid::parse_str(hex).ok()).flatten()
}

/// Sort `databases` and `users` (names as the serving engine lists them)
/// into orphans and kept ones against the `live` workspace ids. Names that
/// are not a workspace database or reader are ignored.
pub fn sweep(databases: &[String], users: &[String], live: &BTreeSet<Uuid>) -> OrphanSweep {
    let mut found: BTreeMap<Uuid, (bool, bool)> = BTreeMap::new();
    for id in databases.iter().filter_map(|d| workspace_of(d.trim(), "")) {
        found.entry(id).or_default().0 = true;
    }
    for id in users.iter().filter_map(|u| workspace_of(u.trim(), "_ro")) {
        found.entry(id).or_default().1 = true;
    }
    let mut out = OrphanSweep::default();
    for (id, (has_database, has_reader)) in found {
        if live.contains(&id) {
            out.kept += 1;
            continue;
        }
        let Ok(names) = WorkspaceDatabase::for_workspace(&id.to_string()) else {
            continue;
        };
        out.orphans.push(Orphan {
            workspace_id: id,
            names,
            has_database,
            has_reader,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(n: u128) -> String {
        Uuid::from_u128(n).simple().to_string()
    }

    #[test]
    fn only_workspaces_without_a_live_row_are_orphans() {
        let live: BTreeSet<Uuid> = [Uuid::from_u128(1)].into();
        let databases = [
            format!("ws_{}", hex(1)),
            format!("ws_{}", hex(2)),
            "default".into(),
            "lake_staging".into(),
            "system".into(),
            format!("ws_{}", hex(0xabc).to_uppercase()),
            format!("ws_{}x", hex(4)),
            "ws_123".into(),
        ];
        let users = [
            format!("ws_{}_ro", hex(1)),
            format!("ws_{}_ro", hex(2)),
            format!("ws_{}_ro", hex(5)),
            "lake_admin".into(),
            format!("ws_{}", hex(6)),
        ];
        let s = sweep(&databases, &users, &live);
        assert_eq!(s.kept, 1);
        let got: Vec<(Uuid, bool, bool)> = s
            .orphans
            .iter()
            .map(|o| (o.workspace_id, o.has_database, o.has_reader))
            .collect();
        assert_eq!(
            got,
            vec![
                (Uuid::from_u128(2), true, true),
                (Uuid::from_u128(5), false, true),
            ]
        );
        assert_eq!(s.orphans[0].names.database, format!("ws_{}", hex(2)));
        assert_eq!(s.orphans[0].names.reader, format!("ws_{}_ro", hex(2)));
        assert_eq!(s.drop_refusal(&live), None);
    }

    #[test]
    fn a_list_that_matches_nothing_refuses_the_drop() {
        let databases = [format!("ws_{}", hex(2))];
        let none = BTreeSet::new();
        let s = sweep(&databases, &[], &none);
        assert_eq!(s.orphans.len(), 1);
        assert!(s.drop_refusal(&none).is_some(), "empty list");
        let wrong: BTreeSet<Uuid> = [Uuid::from_u128(9)].into();
        let s = sweep(&databases, &[], &wrong);
        assert!(s.drop_refusal(&wrong).is_some(), "matches no database");
        let empty = sweep(&[], &[], &wrong);
        assert_eq!(empty, OrphanSweep::default());
        assert_eq!(empty.drop_refusal(&wrong), None);
    }
}
