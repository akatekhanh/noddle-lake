//! SearchRepository: catalog search candidates (phase 14, migration 0039).
//! One query per object type, every term ANDed (domain::search's rule: a
//! dotted term against the full name, any other against the name, comment
//! and column names) with LIKE patterns the trigram indexes of 0039 serve;
//! exact and prefix name matches first. Row-level security keeps it to the
//! unit of work's account (and workspace, for endpoints and indexes).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::search::{Candidate, SearchKind, Terms, is_path_term, like_escape};
use crate::ports::SearchRepository;
use lake_kernel::application::AppResult;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    full_name: String,
    catalog_name: Option<String>,
    schema_name: Option<String>,
    comment: Option<String>,
    owner: Option<String>,
    table_type: Option<String>,
    columns: Option<Vec<String>>,
    updated_at: Option<DateTime<Utc>>,
}

/// The SQL pieces of one object type.
struct Shape {
    /// The select list, every Row column aliased.
    select: &'static str,
    from: &'static str,
    /// Always-true conditions of the type (starts the WHERE clause).
    filter: &'static str,
    name: &'static str,
    full: &'static str,
    comment: Option<&'static str>,
    /// Lowercase column names joined by newlines (lake_search_columns).
    columns: Option<&'static str>,
}

const TABLE_FROM: &str = " FROM tables t JOIN schemas s ON s.id = t.schema_id \
     JOIN catalogs c ON c.id = s.catalog_id";
const TABLE_SELECT: &str = "SELECT t.id, t.name, c.name || '.' || s.name || '.' || t.name AS full_name, \
     c.name AS catalog_name, s.name AS schema_name, t.comment, t.owner, t.table_type, \
     lake_column_names(t.metadata) AS columns, coalesce(t.updated_at, t.created_at) AS updated_at";
const TABLE_FULL: &str = "c.name || '.' || s.name || '.' || t.name";
const OBJECT_SELECT: &str = "SELECT o.id, o.name, c.name || '.' || s.name || '.' || o.name AS full_name, \
     c.name AS catalog_name, s.name AS schema_name, o.comment, o.owner, NULL::text AS table_type, \
     NULL::text[] AS columns, coalesce(o.updated_at, o.created_at) AS updated_at";
const OBJECT_FROM: &str = " FROM uc_objects o JOIN schemas s ON s.id = o.schema_id \
     JOIN catalogs c ON c.id = s.catalog_id";
const OBJECT_FULL: &str = "c.name || '.' || s.name || '.' || o.name";

fn object(filter: &'static str) -> Shape {
    Shape {
        select: OBJECT_SELECT,
        from: OBJECT_FROM,
        filter,
        name: "o.name",
        full: OBJECT_FULL,
        comment: Some("o.comment"),
        columns: None,
    }
}

fn table(filter: &'static str) -> Shape {
    Shape {
        select: TABLE_SELECT,
        from: TABLE_FROM,
        filter,
        name: "t.name",
        full: TABLE_FULL,
        comment: Some("t.comment"),
        columns: Some("lake_search_columns(t.metadata)"),
    }
}

fn shape(kind: SearchKind) -> Shape {
    match kind {
        SearchKind::Catalog => Shape {
            select: "SELECT c.id, c.name, c.name AS full_name, NULL::text AS catalog_name, \
                 NULL::text AS schema_name, c.comment, c.owner, NULL::text AS table_type, \
                 NULL::text[] AS columns, coalesce(c.updated_at, c.created_at) AS updated_at",
            from: " FROM catalogs c",
            filter: "true",
            name: "c.name",
            full: "c.name",
            comment: Some("c.comment"),
            columns: None,
        },
        SearchKind::Schema => Shape {
            select: "SELECT s.id, s.name, c.name || '.' || s.name AS full_name, \
                 c.name AS catalog_name, s.name AS schema_name, s.comment, s.owner, \
                 NULL::text AS table_type, NULL::text[] AS columns, \
                 coalesce(s.updated_at, s.created_at) AS updated_at",
            from: " FROM schemas s JOIN catalogs c ON c.id = s.catalog_id",
            filter: "true",
            name: "s.name",
            full: "c.name || '.' || s.name",
            comment: Some("s.comment"),
            columns: None,
        },
        SearchKind::Table => table(
            "t.state = 'active' AND NOT EXISTS (SELECT 1 FROM vector_indexes v WHERE v.table_id = t.id) \
             AND NOT (t.table_type = ANY(ARRAY['VIEW', 'MATERIALIZED_VIEW', 'METRIC_VIEW']))",
        ),
        SearchKind::View => table(
            "t.state = 'active' AND t.table_type = ANY(ARRAY['VIEW', 'MATERIALIZED_VIEW', 'METRIC_VIEW'])",
        ),
        SearchKind::Volume => object("o.kind = 'volume'"),
        SearchKind::Function => object("o.kind = 'function'"),
        SearchKind::RegisteredModel => object("o.kind = 'registered_model'"),
        SearchKind::ServingEndpoint => Shape {
            select: "SELECT e.id, e.name, e.name AS full_name, NULL::text AS catalog_name, \
                 NULL::text AS schema_name, NULL::text AS comment, e.creator AS owner, \
                 NULL::text AS table_type, NULL::text[] AS columns, e.updated_at",
            from: " FROM serving_endpoints e",
            filter: "true",
            name: "e.name",
            full: "e.name",
            comment: None,
            columns: None,
        },
        SearchKind::VectorIndex => Shape {
            select: "SELECT v.table_id AS id, regexp_replace(v.name, '^.*\\.', '') AS name, \
                 v.name AS full_name, split_part(v.name, '.', 1) AS catalog_name, \
                 split_part(v.name, '.', 2) AS schema_name, t.comment, v.creator AS owner, \
                 NULL::text AS table_type, NULL::text[] AS columns, \
                 coalesce(v.synced_at, v.created_at) AS updated_at",
            from: " FROM vector_indexes v JOIN tables t ON t.id = v.table_id",
            filter: "true",
            // The index name is its full name; matching it is a superset of
            // matching its last part, and the application ranks exactly.
            name: "v.name",
            full: "v.name",
            comment: Some("t.comment"),
            columns: None,
        },
    }
}

/// `%term%`, escaped.
fn contains(term: &str) -> String {
    format!("%{}%", like_escape(term))
}

fn build<'a>(kind: SearchKind, terms: &'a Terms, limit: usize) -> QueryBuilder<'a, Postgres> {
    let s = shape(kind);
    let mut q = QueryBuilder::new(s.select);
    q.push(s.from).push(" WHERE ").push(s.filter);
    for term in &terms.terms {
        let pattern = contains(term);
        if is_path_term(term) {
            q.push(format!(" AND lower({}) LIKE ", s.full))
                .push_bind(pattern)
                .push(" ESCAPE '\\'");
            continue;
        }
        q.push(format!(" AND (lower({}) LIKE ", s.name))
            .push_bind(pattern.clone())
            .push(" ESCAPE '\\'");
        if let Some(comment) = s.comment {
            q.push(format!(" OR lower({comment}) LIKE "))
                .push_bind(pattern.clone())
                .push(" ESCAPE '\\'");
        }
        if let Some(columns) = s.columns {
            q.push(format!(" OR {columns} LIKE "))
                .push_bind(pattern)
                .push(" ESCAPE '\\'");
        }
        q.push(")");
    }
    q.push(format!(" ORDER BY (lower({}) = ", s.name))
        .push_bind(terms.whole.clone())
        .push(format!(") DESC, (lower({}) LIKE ", s.name))
        .push_bind(format!("{}%", like_escape(&terms.whole)))
        .push(format!(
            " ESCAPE '\\') DESC, length({0}), {0} LIMIT ",
            s.full
        ))
        .push_bind(limit as i64);
    q
}

#[async_trait]
impl SearchRepository for PgUnitOfWork {
    async fn candidates(
        &mut self,
        kind: SearchKind,
        terms: &Terms,
        limit: usize,
    ) -> AppResult<Vec<Candidate>> {
        let mut q = build(kind, terms, limit);
        let rows: Vec<Row> = q
            .build_query_as()
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| Candidate {
                kind,
                id: r.id,
                name: r.name,
                full_name: r.full_name,
                catalog_name: r.catalog_name.filter(|s| !s.is_empty()),
                schema_name: r.schema_name.filter(|s| !s.is_empty()),
                comment: r.comment,
                owner: r.owner,
                table_type: r.table_type,
                columns: r.columns.unwrap_or_default(),
                updated_at: r.updated_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::search::VIEW_TYPES;

    #[test]
    fn view_types_match_the_domain() {
        for v in VIEW_TYPES {
            assert!(
                shape(SearchKind::View).filter.contains(&format!("'{v}'")),
                "{v}"
            );
        }
        assert!(shape(SearchKind::Table).filter.contains("vector_indexes"));
    }

    #[test]
    fn dotted_terms_use_the_full_name_and_others_the_indexed_columns() {
        let terms = Terms::parse("sales.ord cust").unwrap();
        let sql = build(SearchKind::Table, &terms, 10).into_sql();
        assert!(
            sql.contains(&format!("lower({TABLE_FULL}) LIKE $1")),
            "{sql}"
        );
        assert!(sql.contains("lower(t.name) LIKE $2"), "{sql}");
        assert!(sql.contains("lower(t.comment) LIKE $3"), "{sql}");
        assert!(
            sql.contains("lake_search_columns(t.metadata) LIKE $4"),
            "{sql}"
        );
        assert!(sql.ends_with("LIMIT $7"), "{sql}");
        let sql = build(SearchKind::ServingEndpoint, &terms, 10).into_sql();
        assert!(!sql.contains("comment) LIKE"), "{sql}");
    }
}
