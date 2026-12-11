//! Change-feed planning: decoded pgoutput messages of one source table ->
//! the final state of every changed key, ready to apply to the lake table as
//! one MERGE (business-spec oltp, AC-OLTP-02).
//!
//! Exactly once in effect: a transaction whose commit ends at or before the
//! LSN the lake table already holds was applied by an earlier run (whose slot
//! advance may never have happened) and is skipped. Applying the remaining
//! transactions in commit order and keeping only each key's last state gives
//! the same table as replaying them one by one.

use std::collections::BTreeMap;

use super::DomainError;
use super::lsn::Lsn;
use super::names::PgTable;
use super::pgoutput::{Message, Relation, Tuple, Value};

/// What one key ends up as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowChange {
    /// Insert or replace the row: (column, value) in source column order;
    /// `None` is SQL NULL.
    Upsert(Vec<(String, Option<String>)>),
    /// Delete the row with this key: (key column, value).
    Delete(Vec<(String, String)>),
}

/// Everything one run applies in one lake commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeedBatch {
    /// A TRUNCATE came first: remove every row before applying `rows`.
    pub truncate: bool,
    /// Key value tuple -> final change, ordered by key.
    pub rows: BTreeMap<Vec<String>, RowChange>,
    /// Source columns, in table order (from the latest relation message).
    pub columns: Vec<String>,
    /// Replica-identity key columns.
    pub key_columns: Vec<String>,
    /// The LSN the lake table holds once this batch commits.
    pub commit_lsn: Lsn,
    pub applied_transactions: usize,
    pub skipped_transactions: usize,
    /// Where the slot may advance once the batch is in the lake: the end of
    /// the last transaction seen, applied or skipped.
    pub advance_to: Option<Lsn>,
}

impl FeedBatch {
    /// Whether a lake commit is needed.
    pub fn has_changes(&self) -> bool {
        self.truncate || !self.rows.is_empty()
    }
}

/// One change inside an open transaction.
#[derive(Clone, Debug)]
enum Pending {
    Write { old: Option<Tuple>, new: Tuple },
    Delete(Tuple),
    Truncate,
}

/// Folds messages, in slot order, into a batch.
pub struct Planner {
    source: PgTable,
    committed: Lsn,
    relation: Option<Relation>,
    open: Vec<Pending>,
    batch: FeedBatch,
}

impl Planner {
    /// `committed` is the LSN the lake table already holds.
    pub fn new(source: PgTable, committed: Lsn) -> Self {
        Planner {
            source,
            committed,
            relation: None,
            open: Vec::new(),
            batch: FeedBatch {
                commit_lsn: committed,
                ..FeedBatch::default()
            },
        }
    }

    pub fn push(&mut self, message: Message) -> Result<(), DomainError> {
        match message {
            Message::Begin => self.open.clear(),
            Message::Relation(r) => self.on_relation(r),
            Message::Insert { relation, new } if self.is_source(relation) => {
                self.open.push(Pending::Write { old: None, new });
            }
            Message::Update { relation, old, new } if self.is_source(relation) => {
                self.open.push(Pending::Write { old, new });
            }
            Message::Delete { relation, old } if self.is_source(relation) => {
                self.open.push(Pending::Delete(old));
            }
            Message::Truncate { relations } if relations.iter().any(|r| self.is_source(*r)) => {
                self.open.push(Pending::Truncate);
            }
            Message::Commit { end_lsn } => self.on_commit(end_lsn)?,
            _ => {}
        }
        Ok(())
    }

    pub fn finish(self) -> FeedBatch {
        self.batch
    }

    fn is_source(&self, relation: u32) -> bool {
        self.relation.as_ref().is_some_and(|r| r.id == relation)
    }

    fn on_relation(&mut self, r: Relation) {
        if r.schema == self.source.schema && r.table == self.source.table {
            self.batch.columns = r.columns.iter().map(|c| c.name.clone()).collect();
            self.batch.key_columns = r
                .columns
                .iter()
                .filter(|c| c.key)
                .map(|c| c.name.clone())
                .collect();
            self.relation = Some(r);
        }
    }

    fn on_commit(&mut self, end_lsn: Lsn) -> Result<(), DomainError> {
        let changes = std::mem::take(&mut self.open);
        self.batch.advance_to = self.batch.advance_to.max(Some(end_lsn));
        if end_lsn <= self.committed {
            self.batch.skipped_transactions += 1;
            return Ok(());
        }
        for change in changes {
            self.apply(change)?;
        }
        self.batch.applied_transactions += 1;
        self.batch.commit_lsn = end_lsn;
        Ok(())
    }

    fn apply(&mut self, change: Pending) -> Result<(), DomainError> {
        match change {
            Pending::Truncate => {
                self.batch.rows.clear();
                self.batch.truncate = true;
            }
            Pending::Delete(old) => {
                let key = self.key(&old)?;
                let delete = self.key_pairs(&key);
                self.batch.rows.insert(key, RowChange::Delete(delete));
            }
            Pending::Write { old, new } => self.write(old, new)?,
        }
        Ok(())
    }

    /// An insert or update: the new row replaces its key; a changed key
    /// also deletes the old one.
    fn write(&mut self, old: Option<Tuple>, new: Tuple) -> Result<(), DomainError> {
        let row = self.resolve(&new, old.as_ref())?;
        let key = self.key(&new)?;
        if let Some(old) = old {
            let old_key = self.key(&old)?;
            if old_key != key {
                let delete = self.key_pairs(&old_key);
                self.batch.rows.insert(old_key, RowChange::Delete(delete));
            }
        }
        self.batch.rows.insert(key, RowChange::Upsert(row));
        Ok(())
    }

    fn relation(&self) -> Result<&Relation, DomainError> {
        self.relation.as_ref().ok_or_else(|| {
            DomainError::Invalid("a change arrived before its relation message".into())
        })
    }

    /// The key values of a tuple, in key-column order.
    fn key(&self, tuple: &Tuple) -> Result<Vec<String>, DomainError> {
        let relation = self.relation()?;
        let mut key = Vec::new();
        for (column, value) in relation.columns.iter().zip(tuple) {
            if !column.key {
                continue;
            }
            match value {
                Value::Text(text) => key.push(text.clone()),
                _ => {
                    return Err(DomainError::Invalid(format!(
                        "key column {} has no value",
                        column.name
                    )));
                }
            }
        }
        if key.is_empty() {
            return Err(DomainError::Invalid(format!(
                "source table {} has no primary key",
                self.source
            )));
        }
        Ok(key)
    }

    fn key_pairs(&self, key: &[String]) -> Vec<(String, String)> {
        self.batch
            .key_columns
            .iter()
            .cloned()
            .zip(key.iter().cloned())
            .collect()
    }

    /// Column values of a new row; an unchanged TOASTed value is taken from
    /// the full old row when the source sends one.
    fn resolve(
        &self,
        new: &Tuple,
        old: Option<&Tuple>,
    ) -> Result<Vec<(String, Option<String>)>, DomainError> {
        let relation = self.relation()?;
        let mut row = Vec::with_capacity(new.len());
        for (i, (column, value)) in relation.columns.iter().zip(new).enumerate() {
            let value = match value {
                Value::Null => None,
                Value::Text(text) => Some(text.clone()),
                Value::Unchanged => match old.and_then(|o| o.get(i)) {
                    Some(Value::Text(text)) => Some(text.clone()),
                    _ => {
                        return Err(DomainError::Invalid(format!(
                            "column {} was not resent by an update (TOAST); set REPLICA IDENTITY FULL on the source table",
                            column.name
                        )));
                    }
                },
            };
            row.push((column.name.clone(), value));
        }
        Ok(row)
    }
}

/// Plan one run over raw pgoutput messages, in slot order.
pub fn plan(
    source: &PgTable,
    committed: Lsn,
    messages: &[Vec<u8>],
) -> Result<FeedBatch, DomainError> {
    let mut planner = Planner::new(source.clone(), committed);
    for bytes in messages {
        planner.push(super::pgoutput::decode(bytes)?)?;
    }
    Ok(planner.finish())
}

#[cfg(test)]
mod tests {
    use super::super::pgoutput::encode::*;
    use super::*;

    fn source() -> PgTable {
        PgTable::parse("public.orders").unwrap()
    }

    fn rel() -> Vec<u8> {
        relation(9, "public", "orders", &[("id", true), ("v", false)])
    }

    /// Two transactions: insert 1, 2; then update 1, delete 2, insert 3.
    fn stream() -> Vec<Vec<u8>> {
        vec![
            begin(),
            rel(),
            insert(9, &[text("1"), text("a")]),
            insert(9, &[text("2"), text("b")]),
            commit(0x100),
            begin(),
            rel(),
            update(9, None, &[text("1"), text("a2")]),
            delete(9, &[text("2"), Value::Null]),
            insert(9, &[text("3"), Value::Null]),
            commit(0x200),
        ]
    }

    fn upsert(pairs: &[(&str, Option<&str>)]) -> RowChange {
        RowChange::Upsert(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
                .collect(),
        )
    }

    // covers("AC-OLTP-02")
    #[test]
    fn keeps_the_last_state_of_every_key_in_commit_order() {
        let batch = plan(&source(), Lsn::ZERO, &stream()).unwrap();
        assert_eq!(batch.applied_transactions, 2);
        assert_eq!(batch.commit_lsn, Lsn(0x200));
        assert_eq!(batch.advance_to, Some(Lsn(0x200)));
        assert_eq!(batch.key_columns, vec!["id"]);
        let rows: Vec<_> = batch.rows.values().cloned().collect();
        assert_eq!(
            rows,
            vec![
                upsert(&[("id", Some("1")), ("v", Some("a2"))]),
                RowChange::Delete(vec![("id".into(), "2".into())]),
                upsert(&[("id", Some("3")), ("v", None)]),
            ]
        );
    }

    // covers("AC-OLTP-02")
    #[test]
    fn a_replay_skips_what_the_lake_already_holds() {
        let replay = plan(&source(), Lsn(0x200), &stream()).unwrap();
        assert!(!replay.has_changes(), "nothing new: no lake commit");
        assert_eq!(replay.skipped_transactions, 2);
        assert_eq!(replay.commit_lsn, Lsn(0x200));
        assert_eq!(
            replay.advance_to,
            Some(Lsn(0x200)),
            "the slot still catches up"
        );
        let half = plan(&source(), Lsn(0x100), &stream()).unwrap();
        assert_eq!(
            (half.skipped_transactions, half.applied_transactions),
            (1, 1)
        );
        assert_eq!(half.rows.len(), 3);
    }

    #[test]
    fn key_changes_truncates_and_toast() {
        let mut messages = vec![
            begin(),
            rel(),
            update(9, Some(&[text("1"), Value::Null]), &[text("5"), text("x")]),
            commit(0x10),
        ];
        let batch = plan(&source(), Lsn::ZERO, &messages).unwrap();
        assert_eq!(batch.rows.len(), 2, "old key deleted, new key written");
        messages.extend([begin(), truncate(&[9]), commit(0x20)]);
        let batch = plan(&source(), Lsn::ZERO, &messages).unwrap();
        assert!(batch.truncate && batch.rows.is_empty());
        let toast = vec![
            begin(),
            rel(),
            update(9, None, &[text("1"), Value::Unchanged]),
            commit(0x10),
        ];
        assert!(plan(&source(), Lsn::ZERO, &toast).is_err());
    }

    #[test]
    fn other_tables_and_keyless_tables() {
        let other = vec![
            begin(),
            relation(4, "public", "other", &[("id", true)]),
            insert(4, &[text("1")]),
            commit(0x10),
        ];
        let batch = plan(&source(), Lsn::ZERO, &other).unwrap();
        assert!(!batch.has_changes());
        assert_eq!(batch.applied_transactions, 1);
        let keyless = vec![
            begin(),
            relation(9, "public", "orders", &[("v", false)]),
            insert(9, &[text("a")]),
            commit(0x10),
        ];
        assert!(plan(&source(), Lsn::ZERO, &keyless).is_err());
    }
}
