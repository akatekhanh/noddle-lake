//! In-memory SearchRepository (migration 0039): the domain's matching rule
//! over the fakes' rows, scoped like the store (account rows, the unit of
//! work's workspace for endpoints and indexes).

use async_trait::async_trait;
use lake_catalog::domain::{SecurableKind, TableState};
use lake_kernel::application::AppResult;

use super::{Mem, MemUow};
use crate::domain::search::{
    Candidate, SearchKind, Terms, VIEW_TYPES, column_names, matches, rank, sort_key,
};
use crate::ports::SearchRepository;

fn base(kind: SearchKind, id: uuid::Uuid, name: &str, full: String) -> Candidate {
    Candidate {
        kind,
        id,
        name: name.to_string(),
        full_name: full,
        catalog_name: None,
        schema_name: None,
        comment: None,
        owner: None,
        table_type: None,
        columns: vec![],
        updated_at: None,
    }
}

fn tables(mem: &Mem, kind: SearchKind) -> Vec<Candidate> {
    let index_tables: Vec<uuid::Uuid> = mem.ai.indexes.iter().map(|i| i.table_id).collect();
    mem.tables
        .iter()
        .filter(|t| t.state == TableState::Active && !index_tables.contains(&t.id))
        .filter(|t| VIEW_TYPES.contains(&t.table_type.as_str()) == (kind == SearchKind::View))
        .map(|t| Candidate {
            catalog_name: Some(t.catalog_name.clone()),
            schema_name: Some(t.schema_name.clone()),
            comment: t.comment.clone(),
            owner: Some(t.audit.owner.clone()),
            table_type: Some(t.table_type.clone()),
            columns: column_names(t.metadata.as_ref()),
            ..base(kind, t.id, &t.name, t.full_name())
        })
        .collect()
}

/// The workspace's serving endpoints or vector indexes (an index is found
/// by its table's id, with its table's comment).
fn ai_objects(mem: &Mem, workspace: uuid::Uuid, kind: SearchKind) -> Vec<Candidate> {
    if kind == SearchKind::ServingEndpoint {
        return mem
            .ai
            .endpoints
            .iter()
            .filter(|e| e.workspace_id == workspace)
            .map(|e| Candidate {
                owner: Some(e.creator.clone()),
                ..base(kind, e.id, &e.name, e.name.clone())
            })
            .collect();
    }
    mem.ai
        .indexes
        .iter()
        .filter(|i| i.workspace_id == workspace)
        .map(|i| {
            let leaf = i.name.rsplit('.').next().unwrap_or(&i.name);
            let comment = mem
                .tables
                .iter()
                .find(|t| t.id == i.table_id)
                .and_then(|t| t.comment.clone());
            Candidate {
                comment,
                owner: Some(i.creator.clone()),
                ..base(kind, i.table_id, leaf, i.name.clone())
            }
        })
        .collect()
}

fn all_of(mem: &Mem, workspace: uuid::Uuid, kind: SearchKind) -> Vec<Candidate> {
    let object = |k: SecurableKind| -> Vec<Candidate> {
        mem.phase9
            .objects
            .iter()
            .filter(|o| o.kind() == k && o.parent.schema_id.is_some())
            .map(|o| Candidate {
                catalog_name: o.parent.catalog_name.clone(),
                schema_name: o.parent.schema_name.clone(),
                comment: o.comment.clone(),
                owner: Some(o.audit.owner.clone()),
                ..base(kind, o.id, &o.name, o.full_name())
            })
            .collect()
    };
    match kind {
        SearchKind::Catalog => mem
            .catalogs
            .iter()
            .map(|c| Candidate {
                comment: c.comment.clone(),
                owner: Some(c.audit.owner.clone()),
                ..base(kind, c.id, &c.name, c.name.clone())
            })
            .collect(),
        SearchKind::Schema => mem
            .schemas
            .iter()
            .map(|s| Candidate {
                catalog_name: Some(s.catalog_name.clone()),
                schema_name: Some(s.name.clone()),
                comment: s.comment.clone(),
                owner: Some(s.audit.owner.clone()),
                ..base(
                    kind,
                    s.id,
                    &s.name,
                    format!("{}.{}", s.catalog_name, s.name),
                )
            })
            .collect(),
        SearchKind::Table | SearchKind::View => tables(mem, kind),
        SearchKind::Volume => object(SecurableKind::Volume),
        SearchKind::Function => object(SecurableKind::Function),
        SearchKind::RegisteredModel => object(SecurableKind::RegisteredModel),
        SearchKind::ServingEndpoint | SearchKind::VectorIndex => ai_objects(mem, workspace, kind),
    }
}

#[async_trait]
impl SearchRepository for MemUow {
    async fn candidates(
        &mut self,
        kind: SearchKind,
        terms: &Terms,
        limit: usize,
    ) -> AppResult<Vec<Candidate>> {
        let mut found: Vec<Candidate> = all_of(&self.work, self.tenant.workspace_id, kind)
            .into_iter()
            .filter(|c| matches(c, terms))
            .collect();
        found.sort_by_key(|c| rank(c, terms).map(|r| sort_key(c, &r)));
        found.truncate(limit);
        Ok(found)
    }
}
