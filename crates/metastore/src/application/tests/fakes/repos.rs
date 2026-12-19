//! In-memory catalog, table, grant and job repositories.

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use crate::domain::{AclLevel, Job, JobQuery};
use crate::ports::JobRepository;
use lake_catalog::domain::{
    BindingType, Catalog, CatalogBinding, Metastore, Schema, SecurableKind, StorageOrphan, Table,
    TableState,
};
use lake_catalog::ports::{
    CatalogRepository, GrantRepository, NewGrant, PointerSwap, TableRepository,
};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Grant;
use lake_kernel::ports::StoredSubject;

pub(super) fn page<T: Clone>(
    items: impl Iterator<Item = T>,
    name: impl Fn(&T) -> String,
    after: Option<&str>,
    limit: usize,
) -> Vec<T> {
    let mut v: Vec<T> = items
        .filter(|i| after.is_none_or(|a| name(i).as_str() > a))
        .collect();
    v.sort_by_key(|i| name(i));
    v.truncate(limit);
    v
}

pub(super) fn dup() -> AppError {
    AppError::AlreadyExists("duplicate".into())
}

#[async_trait]
impl CatalogRepository for MemUow {
    async fn metastore(&mut self) -> AppResult<Option<Metastore>> {
        Ok(self.work.metastore.clone())
    }
    async fn insert_metastore(&mut self, m: &Metastore) -> AppResult<()> {
        self.work.metastore = Some(m.clone());
        Ok(())
    }
    async fn list_catalogs(
        &mut self,
        ms: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Catalog>> {
        Ok(page(
            self.work
                .catalogs
                .iter()
                .filter(|c| c.metastore_id == ms)
                .cloned(),
            |c| c.name.clone(),
            after,
            limit,
        ))
    }
    async fn catalog_by_name(&mut self, ms: Uuid, name: &str) -> AppResult<Option<Catalog>> {
        Ok(self
            .work
            .catalogs
            .iter()
            .find(|c| c.metastore_id == ms && c.name == name)
            .cloned())
    }
    async fn insert_catalog(&mut self, c: &Catalog) -> AppResult<()> {
        if self.work.catalogs.iter().any(|x| x.name == c.name) {
            return Err(dup());
        }
        self.work.catalogs.push(c.clone());
        Ok(())
    }
    async fn list_schemas(
        &mut self,
        catalog: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Schema>> {
        Ok(page(
            self.work
                .schemas
                .iter()
                .filter(|s| s.catalog_id == catalog)
                .cloned(),
            |s| s.name.clone(),
            after,
            limit,
        ))
    }
    async fn schema_by_name(&mut self, catalog: Uuid, name: &str) -> AppResult<Option<Schema>> {
        Ok(self
            .work
            .schemas
            .iter()
            .find(|s| s.catalog_id == catalog && s.name == name)
            .cloned())
    }
    async fn update_catalog(&mut self, c: &Catalog) -> AppResult<()> {
        if let Some(x) = self.work.catalogs.iter_mut().find(|x| x.id == c.id) {
            *x = c.clone();
        }
        Ok(())
    }
    async fn bindings(&mut self, catalog: Uuid) -> AppResult<Vec<CatalogBinding>> {
        let mut v: Vec<CatalogBinding> = self
            .work
            .bindings
            .iter()
            .filter(|(c, _)| *c == catalog)
            .map(|(_, b)| *b)
            .collect();
        v.sort_by_key(|b| b.workspace_id);
        Ok(v)
    }
    async fn put_binding(
        &mut self,
        catalog: Uuid,
        b: &CatalogBinding,
    ) -> AppResult<Option<BindingType>> {
        let before = self.remove_binding(catalog, b.workspace_id).await?;
        self.work.bindings.push((catalog, *b));
        Ok(before)
    }
    async fn remove_binding(
        &mut self,
        catalog: Uuid,
        workspace: Uuid,
    ) -> AppResult<Option<BindingType>> {
        let pos = self
            .work
            .bindings
            .iter()
            .position(|(c, b)| *c == catalog && b.workspace_id == workspace);
        Ok(pos.map(|i| self.work.bindings.remove(i).1.binding_type))
    }
    async fn insert_schema(&mut self, s: &Schema) -> AppResult<()> {
        if self
            .work
            .schemas
            .iter()
            .any(|x| x.catalog_id == s.catalog_id && x.name == s.name)
        {
            return Err(dup());
        }
        self.work.schemas.push(s.clone());
        Ok(())
    }
    async fn delete_schema(&mut self, schema: Uuid) -> AppResult<()> {
        // The foreign keys of tables and uc_objects (0001, 0015).
        let tables = self.work.tables.iter().any(|t| t.schema_id == schema);
        let objects = (self.work.phase9.objects.iter()).any(|o| o.parent.schema_id == Some(schema));
        if tables || objects {
            return Err(AppError::internal("schema still has tables or objects"));
        }
        self.work.schemas.retain(|s| s.id != schema);
        Ok(())
    }
    async fn delete_catalog(&mut self, catalog: Uuid) -> AppResult<()> {
        if self.work.schemas.iter().any(|s| s.catalog_id == catalog) {
            return Err(AppError::internal("catalog still has schemas"));
        }
        self.work.catalogs.retain(|c| c.id != catalog);
        self.work.bindings.retain(|(c, _)| *c != catalog);
        Ok(())
    }
    async fn record_orphans(&mut self, orphans: &[StorageOrphan]) -> AppResult<()> {
        self.work.orphans.extend_from_slice(orphans);
        Ok(())
    }
}

#[async_trait]
impl TableRepository for MemUow {
    async fn list_tables(
        &mut self,
        schema: Uuid,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<Table>> {
        let active = self
            .work
            .tables
            .iter()
            .filter(|t| t.schema_id == schema && t.state == TableState::Active);
        Ok(page(active.cloned(), |t| t.name.clone(), after, limit))
    }
    async fn table_by_name(
        &mut self,
        schema: Uuid,
        name: &str,
        staged: bool,
    ) -> AppResult<Option<Table>> {
        Ok(self
            .work
            .tables
            .iter()
            .find(|t| {
                t.schema_id == schema && t.name == name && (staged || t.state == TableState::Active)
            })
            .cloned())
    }
    async fn table_by_id(&mut self, id: Uuid) -> AppResult<Option<Table>> {
        Ok(self.work.tables.iter().find(|t| t.id == id).cloned())
    }
    async fn insert_table(&mut self, t: &Table) -> AppResult<()> {
        if self
            .work
            .tables
            .iter()
            .any(|x| x.schema_id == t.schema_id && x.name == t.name)
        {
            return Err(dup());
        }
        self.work.tables.push(t.clone());
        Ok(())
    }
    async fn compare_and_swap(&mut self, swap: &PointerSwap<'_>) -> AppResult<bool> {
        let found = self
            .work
            .tables
            .iter_mut()
            .find(|t| t.id == swap.table_id && t.version == swap.expected_version);
        let Some(t) = found else {
            return Ok(false);
        };
        t.metadata_location = Some(swap.metadata_location.to_string());
        t.metadata = Some(swap.metadata.clone());
        t.version += 1;
        t.state = TableState::Active;
        if let Some(comment) = swap.comment {
            t.comment = comment.map(String::from);
        }
        Ok(true)
    }
    async fn delete_table(&mut self, id: Uuid) -> AppResult<()> {
        self.work.tables.retain(|t| t.id != id);
        Ok(())
    }
    async fn staged_tables(&mut self, schema: Uuid) -> AppResult<Vec<Table>> {
        let staged = (self.work.tables.iter())
            .filter(|t| t.schema_id == schema && t.state == TableState::Staged);
        Ok(page(staged.cloned(), |t| t.name.clone(), None, usize::MAX))
    }
}

#[async_trait]
impl GrantRepository for MemUow {
    async fn list(&mut self, kind: SecurableKind, id: Uuid) -> AppResult<Vec<Grant>> {
        Ok(self
            .work
            .grants
            .iter()
            .filter(|(k, i, _, _)| *k == kind && *i == id)
            .map(|(_, _, g, _)| g.clone())
            .collect())
    }
    async fn add(&mut self, kind: SecurableKind, id: Uuid, row: NewGrant<'_>) -> AppResult<bool> {
        if self
            .work
            .grants
            .iter()
            .any(|(k, i, x, _)| *k == kind && *i == id && x == row.grant)
        {
            return Ok(false);
        }
        self.work
            .grants
            .push((kind, id, row.grant.clone(), row.subject.to_string()));
        Ok(true)
    }
    async fn remove(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
        g: &Grant,
    ) -> AppResult<Option<StoredSubject>> {
        let at = self
            .work
            .grants
            .iter()
            .position(|(k, i, x, _)| *k == kind && *i == id && x == g);
        Ok(at.map(|at| StoredSubject(Some(self.work.grants.remove(at).3))))
    }
    async fn remove_all(
        &mut self,
        kind: SecurableKind,
        id: Uuid,
    ) -> AppResult<Vec<(Grant, StoredSubject)>> {
        let (gone, kept) = std::mem::take(&mut self.work.grants)
            .into_iter()
            .partition(|(k, i, _, _)| *k == kind && *i == id);
        self.work.grants = kept;
        Ok(gone
            .into_iter()
            .map(|(_, _, g, s)| (g, StoredSubject(Some(s))))
            .collect())
    }
}

#[async_trait]
impl JobRepository for MemUow {
    async fn insert(&mut self, j: &Job) -> AppResult<()> {
        self.work.jobs.push(j.clone());
        Ok(())
    }
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>> {
        Ok(self.work.jobs.iter().find(|j| j.id == id).cloned())
    }
    async fn list(&mut self, workspace: Uuid, q: &JobQuery) -> AppResult<Vec<Job>> {
        let order = |j: &Job| (j.created_at, j.id);
        let mut v: Vec<Job> = self
            .work
            .jobs
            .iter()
            .filter(|j| j.workspace_id == workspace)
            .filter(|j| q.status.is_none_or(|s| j.status == s))
            .filter(|j| q.after.is_none_or(|a| order(j) < (a.created_at, a.id)))
            .cloned()
            .collect();
        v.sort_by_key(|j| std::cmp::Reverse(order(j)));
        v.truncate(q.limit);
        Ok(v)
    }
    async fn update(&mut self, j: &Job) -> AppResult<()> {
        if let Some(x) = self.work.jobs.iter_mut().find(|x| x.id == j.id) {
            *x = j.clone();
        }
        Ok(())
    }
    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>> {
        Ok(self
            .work
            .acl
            .iter()
            .filter(|(j, _, _, _)| *j == job)
            .map(|(_, p, l, _)| (p.clone(), *l))
            .collect())
    }
    async fn acl_add(&mut self, job: Uuid, p: &str, l: AclLevel, subject: &str) -> AppResult<bool> {
        if self
            .work
            .acl
            .iter()
            .any(|(j, x, y, _)| *j == job && x == p && *y == l)
        {
            return Ok(false);
        }
        self.work
            .acl
            .push((job, p.to_string(), l, subject.to_string()));
        Ok(true)
    }
    async fn acl_remove(
        &mut self,
        job: Uuid,
        p: &str,
        l: AclLevel,
    ) -> AppResult<Option<StoredSubject>> {
        let at = self
            .work
            .acl
            .iter()
            .position(|(j, x, y, _)| *j == job && x == p && *y == l);
        Ok(at.map(|at| StoredSubject(Some(self.work.acl.remove(at).3))))
    }
}
