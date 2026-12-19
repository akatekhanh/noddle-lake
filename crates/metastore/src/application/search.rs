//! searchObjects (phase 14; business-spec catalog_search): the caller's
//! view of the catalog and the workspace's AI objects by name, comment and
//! column names, ranked (domain::search).
//!
//! Security trimming: every type is trimmed with its own listing rule, one
//! batch check per type and request - BROWSE / READ METADATA (the catalog's
//! browse_metadata path) for catalogs, schemas, tables, views, volumes,
//! functions and models; CAN_VIEW for serving endpoints; SELECT for vector
//! indexes (what getVectorIndex needs). The page returned also carries
//! browse_only, asked with one explain call per type (lake_catalog's
//! browse::browse_only), which describes and never decides.
//!
//! Only `mode=keyword` exists; semantic search over the same trimmed
//! candidates is the seam `mode` leaves (a later phase), refused until then.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use lake_catalog::application::{access, browse};
use lake_catalog::domain::{AccessPath, SecurableKind};
use lake_kernel::application::authz::Guard;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

use super::Core;
use crate::domain::search::{Candidate, MatchTier, Ranked, SearchKind, Terms, rank, sort_key};

/// Candidates read per type before trimming; a type with more is reported
/// as truncated (refine the query).
pub const CANDIDATES_PER_TYPE: usize = 200;
/// Results per page, default and most.
pub const DEFAULT_RESULTS: usize = 20;
pub const MAX_RESULTS: usize = 50;

#[derive(Clone, Debug, Default)]
pub struct SearchRequest {
    pub query: String,
    /// Types to return; empty means all. Facets always count every type.
    pub types: Vec<SearchKind>,
    pub max_results: Option<usize>,
    /// `keyword` (default); anything else is refused for now.
    pub mode: Option<String>,
}

/// One visible result.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub kind: SearchKind,
    pub name: String,
    pub full_name: String,
    pub catalog_name: Option<String>,
    pub schema_name: Option<String>,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub table_type: Option<String>,
    pub tier: MatchTier,
    pub matched_columns: Vec<String>,
    pub browse_only: bool,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    /// Visible matches per type (every type, whatever `types` asked for).
    pub facets: Vec<(SearchKind, usize)>,
    /// Some type had more candidates than were examined.
    pub truncated: bool,
}

#[derive(Clone)]
pub struct SearchService {
    core: Arc<Core>,
}

/// How a type's candidates are trimmed.
enum Rule {
    /// The catalog's browse_metadata path on this securable type.
    Browse(SecurableKind),
    /// A declared filter on the candidates' ids.
    Filter(&'static str, AuthzKind),
}

fn rule(kind: SearchKind) -> Rule {
    match kind {
        SearchKind::Catalog => Rule::Browse(SecurableKind::Catalog),
        SearchKind::Schema => Rule::Browse(SecurableKind::Schema),
        SearchKind::Table | SearchKind::View => Rule::Browse(SecurableKind::Table),
        SearchKind::Volume => Rule::Browse(SecurableKind::Volume),
        SearchKind::Function => Rule::Browse(SecurableKind::Function),
        SearchKind::RegisteredModel => Rule::Browse(SecurableKind::RegisteredModel),
        SearchKind::ServingEndpoint => Rule::Filter(
            "filter serving_endpoint CAN_VIEW",
            AuthzKind::ServingEndpoint,
        ),
        SearchKind::VectorIndex => Rule::Filter("filter table SELECT", AuthzKind::Table),
    }
}

/// The batch a type is trimmed in: tables and views share one.
fn batch_of(kind: SearchKind) -> SearchKind {
    if kind.is_table_row() {
        SearchKind::Table
    } else {
        kind
    }
}

fn check_mode(mode: Option<&str>) -> AppResult<()> {
    match mode.map(str::trim).filter(|m| !m.is_empty()) {
        None | Some("keyword") => Ok(()),
        Some(m) => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: mode {m:?} is not available; use keyword"
        ))),
    }
}

impl SearchService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        SearchService { core }
    }

    pub async fn search(&self, p: &Principal, req: SearchRequest) -> AppResult<SearchResults> {
        let g = self.core.guard("searchObjects", p).await?;
        check_mode(req.mode.as_deref())?;
        let terms = Terms::parse(&req.query)?;
        let max = req
            .max_results
            .unwrap_or(DEFAULT_RESULTS)
            .clamp(1, MAX_RESULTS);
        let mut uow = self.core.begin(p.tenant).await?;
        let mut batches: BTreeMap<SearchKind, Vec<(Candidate, Ranked)>> = BTreeMap::new();
        let mut truncated = false;
        for kind in SearchKind::ALL {
            let found = uow
                .search()
                .candidates(kind, &terms, CANDIDATES_PER_TYPE)
                .await?;
            truncated |= found.len() >= CANDIDATES_PER_TYPE;
            let ranked = found
                .into_iter()
                .filter_map(|c| rank(&c, &terms).map(|r| (c, r)));
            batches.entry(batch_of(kind)).or_default().extend(ranked);
        }
        drop(uow);
        let mut visible = Vec::new();
        for (batch, items) in batches {
            visible.extend(trim(&g, batch, items).await?);
        }
        let facets = SearchKind::ALL
            .into_iter()
            .map(|k| (k, visible.iter().filter(|(c, _)| c.kind == k).count()))
            .collect();
        visible.retain(|(c, _)| req.types.is_empty() || req.types.contains(&c.kind));
        visible.sort_by_key(|(c, r)| sort_key(c, r));
        visible.truncate(max);
        let hits = mark(&g, visible).await?;
        Ok(SearchResults {
            hits,
            facets,
            truncated,
        })
    }
}

/// The candidates of one batch the caller may see, with one batch check.
async fn trim(
    g: &Guard<'_>,
    batch: SearchKind,
    items: Vec<(Candidate, Ranked)>,
) -> AppResult<Vec<(Candidate, Ranked)>> {
    if items.is_empty() {
        return Ok(items);
    }
    let ids: Vec<_> = items.iter().map(|(c, _)| c.id).collect();
    let ok = match rule(batch) {
        Rule::Browse(kind) => access::visible(g, AccessPath::BrowseMetadata, kind, &ids).await?,
        Rule::Filter(spec, kind) => g.filter(spec, kind, &ids).await?,
    };
    Ok(items
        .into_iter()
        .zip(ok)
        .filter_map(|(item, ok)| ok.then_some(item))
        .collect())
}

/// The page's hits with browse_only: one explain per securable type on the
/// page; endpoints and indexes (seen through CAN_VIEW and SELECT) never are.
async fn mark(g: &Guard<'_>, page: Vec<(Candidate, Ranked)>) -> AppResult<Vec<SearchHit>> {
    let mut flags = vec![false; page.len()];
    for kind in SearchKind::ALL.into_iter().filter(|k| *k == batch_of(*k)) {
        let Rule::Browse(securable) = rule(kind) else {
            continue;
        };
        let at: Vec<usize> = (0..page.len())
            .filter(|i| batch_of(page[*i].0.kind) == kind)
            .collect();
        if at.is_empty() {
            continue;
        }
        let ids: Vec<_> = at.iter().map(|i| page[*i].0.id).collect();
        for (i, f) in at
            .into_iter()
            .zip(browse::browse_only(g, securable, &ids).await?)
        {
            flags[i] = f;
        }
    }
    Ok(page
        .into_iter()
        .zip(flags)
        .map(|((c, r), browse_only)| SearchHit {
            kind: c.kind,
            name: c.name,
            full_name: c.full_name,
            catalog_name: c.catalog_name,
            schema_name: c.schema_name,
            comment: c.comment,
            owner: c.owner,
            table_type: c.table_type,
            tier: r.tier,
            matched_columns: r.matched_columns,
            browse_only,
            updated_at: c.updated_at,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_keyword_mode_is_served() {
        assert!(check_mode(None).is_ok());
        assert!(check_mode(Some("keyword")).is_ok());
        assert!(check_mode(Some("")).is_ok());
        assert!(check_mode(Some("semantic")).is_err());
    }

    #[test]
    fn tables_and_views_share_a_batch() {
        assert_eq!(batch_of(SearchKind::View), SearchKind::Table);
        assert_eq!(batch_of(SearchKind::VectorIndex), SearchKind::VectorIndex);
        assert!(matches!(
            rule(SearchKind::ServingEndpoint),
            Rule::Filter(_, AuthzKind::ServingEndpoint)
        ));
    }
}
