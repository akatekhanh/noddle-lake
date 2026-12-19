//! Catalog search (searchObjects, phase 14; business-spec catalog_search):
//! the query's terms, what a candidate is, the matching rule every store
//! applies and the ranking. Pure; M1 only (names, comments, column names).
//!
//! Matching: the query is split on whitespace into lowercase terms; a term
//! with a dot matches a full name (`sales.orders` finds main.sales.orders),
//! any other term matches the object's own name, one of its column names
//! or its comment. A candidate matches when every term does.
//!
//! Ranking (best first): exact name or full name, name prefix, token
//! prefix (a term starts a word of the name: `ord` in `daily_orders`),
//! name substring, column name, comment; then shorter full names first.

use chrono::{DateTime, Utc};
use lake_kernel::application::{AppError, AppResult};
use uuid::Uuid;

/// Longest query accepted (characters).
pub const MAX_QUERY: usize = 200;
/// Most terms a query may have.
pub const MAX_TERMS: usize = 8;
/// Matched column names returned per result.
pub const MAX_MATCHED_COLUMNS: usize = 5;

/// The object types search covers, in the order results of equal rank sort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SearchKind {
    Catalog,
    Schema,
    Table,
    View,
    Volume,
    Function,
    RegisteredModel,
    ServingEndpoint,
    VectorIndex,
}

impl SearchKind {
    pub const ALL: [SearchKind; 9] = [
        SearchKind::Catalog,
        SearchKind::Schema,
        SearchKind::Table,
        SearchKind::View,
        SearchKind::Volume,
        SearchKind::Function,
        SearchKind::RegisteredModel,
        SearchKind::ServingEndpoint,
        SearchKind::VectorIndex,
    ];

    /// The openapi SearchResult.type value.
    pub fn as_str(self) -> &'static str {
        match self {
            SearchKind::Catalog => "catalog",
            SearchKind::Schema => "schema",
            SearchKind::Table => "table",
            SearchKind::View => "view",
            SearchKind::Volume => "volume",
            SearchKind::Function => "function",
            SearchKind::RegisteredModel => "registered_model",
            SearchKind::ServingEndpoint => "serving_endpoint",
            SearchKind::VectorIndex => "vector_index",
        }
    }

    pub fn parse(s: &str) -> AppResult<SearchKind> {
        SearchKind::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| {
                AppError::invalid(format!(
                    "INVALID_PARAMETER_VALUE: unknown type {s:?}; use one of {}",
                    SearchKind::ALL.map(SearchKind::as_str).join(", ")
                ))
            })
    }

    /// `types=table,view` (comma-separated); empty or absent means all.
    pub fn parse_list(raw: Option<&str>) -> AppResult<Vec<SearchKind>> {
        let mut out = Vec::new();
        for part in raw.unwrap_or_default().split(',') {
            if part.trim().is_empty() {
                continue;
            }
            let k = SearchKind::parse(part)?;
            if !out.contains(&k) {
                out.push(k);
            }
        }
        Ok(out)
    }

    /// Kinds stored as catalog tables (the `tables` rows).
    pub fn is_table_row(self) -> bool {
        matches!(self, SearchKind::Table | SearchKind::View)
    }
}

/// `table_type` values that make a table row a view.
pub const VIEW_TYPES: [&str; 3] = ["VIEW", "MATERIALIZED_VIEW", "METRIC_VIEW"];

/// One object a store found for a query (M1).
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub kind: SearchKind,
    /// The id visibility is checked on: the object's own, or the table of a
    /// vector index.
    pub id: Uuid,
    /// The object's own name (an index's last part).
    pub name: String,
    /// `catalog.schema.name`, `catalog.schema`, the catalog or endpoint name.
    pub full_name: String,
    pub catalog_name: Option<String>,
    pub schema_name: Option<String>,
    pub comment: Option<String>,
    pub owner: Option<String>,
    pub table_type: Option<String>,
    /// Top-level column names (tables and views).
    pub columns: Vec<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Top-level column names of a table's current Iceberg schema, as the
/// store's lake_column_names() reads them (migration 0039).
pub fn column_names(metadata: Option<&serde_json::Value>) -> Vec<String> {
    let Some(m) = metadata else { return vec![] };
    let current = m
        .get("current-schema-id")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    m.get("schemas")
        .and_then(serde_json::Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|s| s.get("schema-id").and_then(serde_json::Value::as_i64) == Some(current))
        })
        .and_then(|s| s.get("fields"))
        .and_then(serde_json::Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|f| f.get("name").and_then(serde_json::Value::as_str))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// A parsed query: the whole (lowercase, single-spaced) and its terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    pub whole: String,
    pub terms: Vec<String>,
}

impl Terms {
    pub fn parse(q: &str) -> AppResult<Terms> {
        let q = q.trim();
        if q.is_empty() {
            return Err(AppError::invalid("INVALID_PARAMETER_VALUE: q is required"));
        }
        if q.chars().count() > MAX_QUERY {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: q is at most {MAX_QUERY} characters"
            )));
        }
        let terms: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
        if terms.len() > MAX_TERMS {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: q has at most {MAX_TERMS} words"
            )));
        }
        Ok(Terms {
            whole: terms.join(" "),
            terms,
        })
    }
}

/// Whether a term matches a full name rather than a name (it has a dot).
pub fn is_path_term(term: &str) -> bool {
    term.contains('.')
}

/// Escape `%`, `_` and `\` for a LIKE pattern with ESCAPE '\'.
pub fn like_escape(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    for c in term.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Where a term matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Name,
    Column,
    Comment,
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn term_hit(c: &Candidate, term: &str) -> Option<Hit> {
    if is_path_term(term) {
        return lower(&c.full_name).contains(term).then_some(Hit::Name);
    }
    if lower(&c.name).contains(term) {
        return Some(Hit::Name);
    }
    if c.columns.iter().any(|col| lower(col).contains(term)) {
        return Some(Hit::Column);
    }
    let comment = c.comment.as_deref().map(lower).unwrap_or_default();
    comment.contains(term).then_some(Hit::Comment)
}

/// Whether the candidate matches every term (the stores' rule).
pub fn matches(c: &Candidate, terms: &Terms) -> bool {
    terms.terms.iter().all(|t| term_hit(c, t).is_some())
}

/// How well a result matched, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchTier {
    Exact,
    Prefix,
    Token,
    Name,
    Column,
    Comment,
}

impl MatchTier {
    /// The openapi SearchResult.match value.
    pub fn as_str(self) -> &'static str {
        match self {
            MatchTier::Exact => "exact",
            MatchTier::Prefix => "prefix",
            MatchTier::Token => "token",
            MatchTier::Name => "name",
            MatchTier::Column => "column",
            MatchTier::Comment => "comment",
        }
    }
}

fn is_separator(c: char) -> bool {
    matches!(c, '.' | '_' | '-' | ' ' | '/')
}

/// Whether `term` starts a word of `text` (words split on . _ - space /).
fn starts_word(text: &str, term: &str) -> bool {
    text.match_indices(term)
        .any(|(i, _)| i == 0 || text[..i].chars().next_back().is_some_and(is_separator))
}

/// A ranked candidate: its tier and the column names a term matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub tier: MatchTier,
    pub matched_columns: Vec<String>,
}

/// The candidate's rank for the query, or None when it does not match.
pub fn rank(c: &Candidate, terms: &Terms) -> Option<Ranked> {
    let hits: Vec<Hit> = terms
        .terms
        .iter()
        .map(|t| term_hit(c, t))
        .collect::<Option<_>>()?;
    let (name, full) = (lower(&c.name), lower(&c.full_name));
    let q = terms.whole.as_str();
    let tier = if name == q || full == q {
        MatchTier::Exact
    } else if name.starts_with(q) || full.starts_with(q) {
        MatchTier::Prefix
    } else if hits.contains(&Hit::Comment) {
        MatchTier::Comment
    } else if hits.contains(&Hit::Column) {
        MatchTier::Column
    } else if terms.terms.iter().all(|t| {
        if is_path_term(t) {
            starts_word(&full, t)
        } else {
            starts_word(&name, t)
        }
    }) {
        MatchTier::Token
    } else {
        MatchTier::Name
    };
    let matched_columns = c
        .columns
        .iter()
        .filter(|col| {
            let col = lower(col);
            terms
                .terms
                .iter()
                .any(|t| !is_path_term(t) && col.contains(t.as_str()))
        })
        .take(MAX_MATCHED_COLUMNS)
        .cloned()
        .collect();
    Some(Ranked {
        tier,
        matched_columns,
    })
}

/// Sort key of a ranked result: tier, then shorter and alphabetical full
/// names, then type.
pub fn sort_key(c: &Candidate, r: &Ranked) -> (MatchTier, usize, String, SearchKind) {
    (r.tier, c.full_name.len(), lower(&c.full_name), c.kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(full: &str, columns: &[&str], comment: Option<&str>) -> Candidate {
        Candidate {
            kind: SearchKind::Table,
            id: Uuid::nil(),
            name: full.rsplit('.').next().unwrap().to_string(),
            full_name: full.to_string(),
            catalog_name: None,
            schema_name: None,
            comment: comment.map(String::from),
            owner: None,
            table_type: None,
            columns: columns.iter().map(|c| c.to_string()).collect(),
            updated_at: None,
        }
    }

    fn tier(c: &Candidate, q: &str) -> Option<MatchTier> {
        rank(c, &Terms::parse(q).unwrap()).map(|r| r.tier)
    }

    // covers("AC-AI14-11")
    #[test]
    fn exact_beats_prefix_beats_token_beats_comment() {
        let orders = table("main.sales.orders", &["order_id"], None);
        let daily = table("main.sales.daily_orders", &[], None);
        let reorders = table("main.sales.reorders", &[], None);
        let by_col = table("main.sales.lines", &["orders_ref"], None);
        let by_comment = table("main.sales.facts", &[], Some("All Orders, daily"));
        assert_eq!(tier(&orders, "orders"), Some(MatchTier::Exact));
        assert_eq!(tier(&orders, "ord"), Some(MatchTier::Prefix));
        assert_eq!(tier(&daily, "orders"), Some(MatchTier::Token));
        assert_eq!(tier(&reorders, "orders"), Some(MatchTier::Name));
        assert_eq!(tier(&by_col, "orders"), Some(MatchTier::Column));
        assert_eq!(tier(&by_comment, "orders"), Some(MatchTier::Comment));
        assert!(MatchTier::Exact < MatchTier::Prefix);
        assert!(MatchTier::Prefix < MatchTier::Token);
        assert!(MatchTier::Token < MatchTier::Comment);
        let mut all = [&by_comment, &reorders, &daily, &orders, &by_col];
        let t = Terms::parse("orders").unwrap();
        all.sort_by_key(|c| sort_key(c, &rank(c, &t).unwrap()));
        let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["orders", "daily_orders", "reorders", "lines", "facts"]
        );
    }

    #[test]
    fn dotted_terms_match_full_names_and_every_term_must_match() {
        let t = table(
            "main.sales.orders",
            &["customer_id"],
            Some("one row per order"),
        );
        assert_eq!(tier(&t, "main.sales.orders"), Some(MatchTier::Exact));
        assert_eq!(tier(&t, "sales.ord"), Some(MatchTier::Token));
        assert_eq!(tier(&t, "main.sal"), Some(MatchTier::Prefix));
        assert!(
            tier(&t, "sales").is_none(),
            "a plain term matches the name only"
        );
        assert_eq!(tier(&t, "orders customer"), Some(MatchTier::Column));
        assert!(tier(&t, "orders invoice").is_none());
        let r = rank(&t, &Terms::parse("cust").unwrap()).unwrap();
        assert_eq!(r.matched_columns, vec!["customer_id".to_string()]);
    }

    #[test]
    fn queries_are_bounded_and_types_parse() {
        assert!(Terms::parse("  ").is_err());
        assert!(Terms::parse(&"x".repeat(MAX_QUERY + 1)).is_err());
        assert!(Terms::parse("a b c d e f g h i").is_err());
        assert_eq!(
            Terms::parse(" Sales  Orders ").unwrap().whole,
            "sales orders"
        );
        assert_eq!(
            SearchKind::parse_list(Some("table, view,table")).unwrap(),
            vec![SearchKind::Table, SearchKind::View]
        );
        assert!(SearchKind::parse_list(Some("dashboard")).is_err());
        assert!(SearchKind::parse_list(None).unwrap().is_empty());
        assert_eq!(like_escape("a_b%c\\"), "a\\_b\\%c\\\\");
    }
}
