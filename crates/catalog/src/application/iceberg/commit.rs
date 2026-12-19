//! Iceberg commits: check requirements, apply updates, write the new metadata
//! file with the service identity, then compare-and-swap the pointer. A lost
//! race or failed requirement is a CommitFailedException (409); the client
//! retries (data_paths.job_reads_and_writes_a_table).

use std::str::FromStr;

use iceberg::MetadataLocation;
use iceberg::spec::TableMetadata;

use lake_kernel::application::{AppError, AppResult, Guard};
use lake_kernel::domain::Principal;

use super::tables::parse_metadata;
use super::{IcebergService, TableChange, iceberg_error, namespace_name};
use crate::application::access::{self, Target};
use crate::application::{resolve, system};
use crate::domain::{AccessPath, SecurableKind, Table, TableState};
use crate::ports::PointerSwap;

#[derive(Clone, Debug)]
pub struct Committed {
    pub metadata_location: String,
    pub metadata: TableMetadata,
}

/// Pure: the metadata a change produces from a table's current state.
pub fn apply_change(t: &Table, change: &TableChange) -> AppResult<Committed> {
    let current = parse_metadata(t)?;
    let staged = t.state == TableState::Staged;
    for r in &change.requirements {
        r.check(if staged { None } else { Some(&current) })
            .map_err(iceberg_error)?;
    }
    let mut builder = current.into_builder(t.metadata_location.clone());
    for u in change.updates.iter().cloned() {
        builder = u.apply(builder).map_err(iceberg_error)?;
    }
    let metadata = builder.build().map_err(iceberg_error)?.metadata;
    if metadata.location().trim_end_matches('/') != t.storage_location.trim_end_matches('/') {
        return Err(AppError::invalid(
            "a managed table's location cannot change",
        ));
    }
    let location = match (&t.metadata_location, staged) {
        (Some(current), false) => MetadataLocation::from_str(current)
            .map_err(iceberg_error)?
            .with_next_version()
            .try_with_new_metadata(&metadata)
            .map_err(iceberg_error)?
            .to_string(),
        _ => MetadataLocation::try_new_with_metadata(&metadata)
            .map_err(iceberg_error)?
            .to_string(),
    };
    Ok(Committed {
        metadata_location: location,
        metadata,
    })
}

impl IcebergService {
    /// Commit one table; `change` names the namespace and table.
    pub async fn commit_table(
        &self,
        p: &Principal,
        catalog: &str,
        change: TableChange,
    ) -> AppResult<Committed> {
        let done = self
            .commit_many(p, "icebergCommitTable", catalog, vec![change])
            .await?;
        done.into_iter()
            .next()
            .ok_or_else(|| AppError::internal("a one-table commit returned nothing"))
    }

    /// All-or-nothing commit of several tables of one catalog.
    pub async fn commit_transaction(
        &self,
        p: &Principal,
        catalog: &str,
        changes: Vec<TableChange>,
    ) -> AppResult<()> {
        if changes.is_empty() {
            return Err(AppError::invalid("table-changes must not be empty"));
        }
        self.commit_many(p, "icebergCommitTransaction", catalog, changes)
            .await
            .map(|_| ())
    }

    async fn commit_many(
        &self,
        p: &Principal,
        op: &'static str,
        catalog: &str,
        changes: Vec<TableChange>,
    ) -> AppResult<Vec<Committed>> {
        let g = self.core.guard(op, p).await?;
        self.commit_with(&g, catalog, changes).await
    }

    /// commit_many after the guard (updateTable makes its own).
    pub(super) async fn commit_with(
        &self,
        g: &Guard<'_>,
        catalog: &str,
        changes: Vec<TableChange>,
    ) -> AppResult<Vec<Committed>> {
        let p = g.principal();
        system::ensure_writable(catalog, p)?;
        let tables = self.tables_of(p, catalog, &changes).await?;
        for t in &tables {
            let target = Target::of(SecurableKind::Table, t.id);
            access::require(g, AccessPath::WriteTable, target).await?;
        }
        let mut results = Vec::with_capacity(changes.len());
        for (t, c) in tables.iter().zip(&changes) {
            let done = apply_change(t, c)?;
            let body = serde_json::to_vec(&done.metadata).map_err(anyhow::Error::from)?;
            self.core
                .deps
                .metadata
                .write(p.tenant, &done.metadata_location, body)
                .await?;
            results.push(done);
        }
        self.swap_pointers(p, &tables, &results).await?;
        Ok(results)
    }

    /// Resolve every changed table (staged ones included).
    async fn tables_of(
        &self,
        p: &Principal,
        catalog: &str,
        changes: &[TableChange],
    ) -> AppResult<Vec<Table>> {
        let mut uow = self.core.begin(p.tenant).await?;
        let mut tables = Vec::with_capacity(changes.len());
        for c in changes {
            let ns = namespace_name(&c.namespace)?;
            let (_, _, t) = resolve::table(uow.as_mut(), catalog, &ns, &c.table, true).await?;
            crate::application::foreign::ensure_writable_table(&t)?;
            tables.push(t);
        }
        Ok(tables)
    }

    /// Compare-and-swap every pointer in one transaction; any lost race aborts all.
    async fn swap_pointers(
        &self,
        p: &Principal,
        tables: &[Table],
        results: &[Committed],
    ) -> AppResult<()> {
        let mut uow = self.core.begin(p.tenant).await?;
        for (t, done) in tables.iter().zip(results) {
            let metadata = serde_json::to_value(&done.metadata).map_err(anyhow::Error::from)?;
            let swap = PointerSwap {
                table_id: t.id,
                expected_version: t.version,
                metadata_location: &done.metadata_location,
                metadata: &metadata,
                updated_by: &p.name,
                comment: comment_change(t, &done.metadata),
            };
            if !uow.tables().compare_and_swap(&swap).await? {
                return Err(AppError::CommitConflict(format!(
                    "table {} was changed by another commit; reload and retry",
                    t.full_name()
                )));
            }
        }
        self.core.commit(uow, p.tenant).await
    }
}

/// The table comment a commit sets: the Iceberg `comment` property when the
/// commit changed it (the table's comment is that property, as at create).
fn comment_change<'a>(t: &Table, next: &'a TableMetadata) -> Option<Option<&'a str>> {
    let before = t
        .metadata
        .as_ref()
        .and_then(|m| m.pointer("/properties/comment"))
        .and_then(serde_json::Value::as_str);
    let after = next.properties().get("comment").map(String::as_str);
    (before != after).then_some(after)
}
