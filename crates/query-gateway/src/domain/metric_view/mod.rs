//! Metric views in warehouse statements (business-spec metric_views,
//! phase 15): `SELECT region, MEASURE(revenue) FROM c.s.mv ... GROUP BY
//! ALL` becomes plain SQL over the view's sources before statement::check,
//! so the usual table checks, federation's policy rewrite and the engine
//! then see only the sources, read as the caller (caller's rights).
//!
//! - `referenced` lists a statement's tables (`catalog.schema.table`), so
//!   the control plane can say which are metric views.
//! - `expand` rewrites every SELECT that reads a metric view: its FROM
//!   becomes the source with the view's joins (LEFT JOIN), dimensions named
//!   as columns become their expressions, `MEASURE(<name>)` the measure's
//!   aggregate, and the view's filter is ANDed into WHERE. Everything is
//!   sqlparser AST built from parsed definition parts; nothing is spliced
//!   into SQL text.

mod expand;
mod prepared;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use serde::Deserialize;
use sqlparser::ast::{Ident, ObjectName, Query, Statement, Visit, Visitor};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;

use super::statement::Defaults;
pub use expand::expand;

/// One join of a definition (openapi MetricViewJoin).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct JoinDef {
    pub name: String,
    pub source: String,
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default)]
    pub using: Vec<String>,
    #[serde(default)]
    pub joins: Vec<JoinDef>,
}

/// A dimension or measure: only the name and expression matter here.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FieldDef {
    pub name: String,
    pub expr: String,
}

/// A metric view definition as the control plane parsed it (openapi
/// MetricViewSpec).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MetricViewDef {
    pub source: String,
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default)]
    pub joins: Vec<JoinDef>,
    #[serde(default)]
    pub dimensions: Vec<FieldDef>,
    #[serde(default)]
    pub measures: Vec<FieldDef>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MetricViewError {
    /// The statement's own mistake (unknown measure or dimension, SELECT *,
    /// a bare measure, MEASURE() without a metric view).
    #[error("INVALID_PARAMETER_VALUE: {0}")]
    Invalid(String),
    /// A stored definition this gateway cannot read (never the caller's fault).
    #[error(
        "INVALID_PARAMETER_VALUE: the metric view {0} has a definition that cannot be expanded: {1}"
    )]
    Definition(String, String),
}

/// An identifier as the catalog spells it: unquoted names fold to lower case.
pub(crate) fn spelled(ident: &Ident) -> String {
    match ident.quote_style {
        Some(_) => ident.value.clone(),
        None => ident.value.to_ascii_lowercase(),
    }
}

/// `catalog.schema.table` of a relation name with the defaults applied;
/// None for a CTE, a non-identifier part or a name the defaults cannot complete.
pub(crate) fn full_name(
    name: &ObjectName,
    defaults: &Defaults,
    ctes: &BTreeSet<String>,
) -> Option<String> {
    let parts: Vec<String> = name
        .0
        .iter()
        .map(|p| p.as_ident().map(spelled))
        .collect::<Option<_>>()?;
    let full = match parts.as_slice() {
        [t] if ctes.contains(t) => return None,
        [t] => [
            defaults.catalog.clone()?,
            defaults.schema.clone()?,
            t.clone(),
        ],
        [s, t] => [defaults.catalog.clone()?, s.clone(), t.clone()],
        [c, s, t] => [c.clone(), s.clone(), t.clone()],
        _ => return None,
    };
    Some(full.join("."))
}

/// CTE names a query declares (pre-order, so a reference after them is known).
pub(crate) fn cte_names(query: &Query, into: &mut BTreeSet<String>) {
    for cte in query.with.iter().flat_map(|w| &w.cte_tables) {
        into.insert(spelled(&cte.alias.name));
    }
}

struct Referenced<'a> {
    defaults: &'a Defaults,
    ctes: BTreeSet<String>,
    names: BTreeSet<String>,
}

impl Visitor for Referenced<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        cte_names(query, &mut self.ctes);
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        if let Some(n) = full_name(relation, self.defaults, &self.ctes) {
            self.names.insert(n);
        }
        ControlFlow::Continue(())
    }
}

/// The tables a statement names (`catalog.schema.table`); empty when it
/// does not parse (statement::check then says why).
pub fn referenced(sql: &str, defaults: &Defaults) -> BTreeSet<String> {
    let Ok(statements) = Parser::parse_sql(&DuckDbDialect {}, sql) else {
        return BTreeSet::new();
    };
    let mut r = Referenced {
        defaults,
        ctes: BTreeSet::new(),
        names: BTreeSet::new(),
    };
    for s in &statements {
        if let Statement::Query(_) = s {
            let _ = s.visit(&mut r);
        }
    }
    r.names
}

/// Whether the statement calls MEASURE() anywhere (a cheap textual test;
/// `expand` decides).
pub fn mentions_measure(sql: &str) -> bool {
    sql.to_ascii_lowercase().contains("measure")
}

/// The metric views a statement reads, by full name.
pub type Views = BTreeMap<String, MetricViewDef>;
