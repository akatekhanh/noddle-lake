//! searchObjects (phase 14): GET /api/1.0/lake/search. Thin: parse the
//! query string, call the search service, shape the openapi SearchResults.

use axum::Json;
use axum::extract::{Query, State};
use axum::routing::on;
use serde::{Deserialize, Serialize};

use super::auth::Caller;
use super::error::UcError;
use super::{AppState, Route, route};
use crate::application::search::{SearchHit, SearchRequest, SearchResults};
use crate::domain::search::SearchKind;

pub const ROUTES_SEARCH: &[Route] = &[route("searchObjects", "get", "/1.0/lake/search", |f| {
    on(f, search_objects)
})];

/// operationId -> first openapi tag.
pub const SERVICES_SEARCH: &[(&str, &str)] = &[("searchObjects", "catalog")];

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    /// Comma-separated SearchResult types.
    pub types: Option<String>,
    pub max_results: Option<usize>,
    pub mode: Option<String>,
}

#[derive(Serialize)]
pub struct SearchResultDto {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub name: String,
    pub full_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_type: Option<String>,
    #[serde(rename = "match")]
    pub tier: &'static str,
    pub matched_columns: Vec<String>,
    pub browse_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

#[derive(Serialize)]
pub struct FacetDto {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub count: usize,
}

#[derive(Serialize)]
pub struct SearchResultsDto {
    pub results: Vec<SearchResultDto>,
    pub facets: Vec<FacetDto>,
    pub truncated: bool,
}

impl From<SearchHit> for SearchResultDto {
    fn from(h: SearchHit) -> Self {
        SearchResultDto {
            kind: h.kind.as_str(),
            name: h.name,
            full_name: h.full_name,
            catalog_name: h.catalog_name,
            schema_name: h.schema_name,
            comment: h.comment,
            owner: h.owner,
            table_type: h.table_type,
            tier: h.tier.as_str(),
            matched_columns: h.matched_columns,
            browse_only: h.browse_only,
            updated_at: h.updated_at.map(|t| t.timestamp_millis()),
        }
    }
}

impl From<SearchResults> for SearchResultsDto {
    fn from(r: SearchResults) -> Self {
        SearchResultsDto {
            results: r.hits.into_iter().map(Into::into).collect(),
            facets: r
                .facets
                .into_iter()
                .map(|(k, count)| FacetDto {
                    kind: k.as_str(),
                    count,
                })
                .collect(),
            truncated: r.truncated,
        }
    }
}

pub async fn search_objects(
    State(s): State<AppState>,
    Caller(p): Caller,
    Query(q): Query<SearchQuery>,
) -> Result<Json<SearchResultsDto>, UcError> {
    let req = SearchRequest {
        query: q.q.unwrap_or_default(),
        types: SearchKind::parse_list(q.types.as_deref())?,
        max_results: q.max_results,
        mode: q.mode,
    };
    Ok(Json(s.services.search.search(&p, req).await?.into()))
}
