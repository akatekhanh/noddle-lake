//! The SQL parts of a metric view definition, checked with sqlparser (the
//! DuckDB dialect the warehouses run): sources, the filter, join conditions
//! and the dimension and measure expressions.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Expr, Ident, ObjectName, Query, Statement, Visit, Visitor, visit_expressions,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::Token;

use super::Problem;

/// Aggregate functions a measure may use (DuckDB's, lower case); quality
/// monitors' custom metrics use the same list.
pub(crate) const AGGREGATES: &[&str] = &[
    "sum",
    "count",
    "avg",
    "mean",
    "min",
    "max",
    "count_if",
    "countif",
    "count_star",
    "approx_count_distinct",
    "any_value",
    "arbitrary",
    "first",
    "last",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "median",
    "mode",
    "quantile",
    "quantile_cont",
    "quantile_disc",
    "percentile_cont",
    "percentile_disc",
    "approx_quantile",
    "arg_min",
    "arg_max",
    "argmin",
    "argmax",
    "min_by",
    "max_by",
    "string_agg",
    "group_concat",
    "listagg",
    "list",
    "array_agg",
    "bool_and",
    "bool_or",
    "every",
    "product",
    "corr",
    "covar_pop",
    "covar_samp",
    "regr_avgx",
    "regr_avgy",
    "regr_count",
    "regr_intercept",
    "regr_r2",
    "regr_slope",
    "regr_sxx",
    "regr_sxy",
    "regr_syy",
    "kurtosis",
    "skewness",
    "entropy",
    "bit_and",
    "bit_or",
    "bit_xor",
    "histogram",
    "fsum",
    "sumkahan",
    "kahan_sum",
    "favg",
    "geomean",
    "geometric_mean",
];

/// What one expression contains.
#[derive(Default)]
struct Scan {
    aggregate: Option<String>,
    window: bool,
    subquery: bool,
    measure_call: bool,
    /// Qualifiers of qualified columns, as written.
    qualifiers: Vec<String>,
    /// Column references with more than two parts.
    deep: Vec<String>,
}

fn function_name(name: &ObjectName) -> String {
    name.0
        .last()
        .and_then(|p| p.as_ident())
        .map(|i| i.value.to_ascii_lowercase())
        .unwrap_or_default()
}

fn scan(expr: &Expr) -> Scan {
    let mut s = Scan::default();
    let _ = visit_expressions(expr, |e| {
        match e {
            Expr::Function(f) => {
                let name = function_name(&f.name);
                if f.over.is_some() {
                    s.window = true;
                } else if AGGREGATES.contains(&name.as_str()) && s.aggregate.is_none() {
                    s.aggregate = Some(name.to_ascii_uppercase());
                }
                if name == "measure" {
                    s.measure_call = true;
                }
            }
            Expr::Subquery(_) | Expr::InSubquery { .. } | Expr::Exists { .. } => {
                s.subquery = true;
            }
            Expr::CompoundIdentifier(parts) => match parts.as_slice() {
                [q, _] => s.qualifiers.push(q.value.clone()),
                _ => s.deep.push(
                    parts
                        .iter()
                        .map(|p| p.value.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                ),
            },
            _ => {}
        }
        ControlFlow::<()>::Continue(())
    });
    s
}

/// One SQL expression, nothing after it.
pub(crate) fn parse_expr(sql: &str) -> Result<Expr, String> {
    let mut parser = Parser::new(&DuckDbDialect {})
        .try_with_sql(sql)
        .map_err(|e| e.to_string())?;
    let expr = parser.parse_expr().map_err(|e| e.to_string())?;
    if parser.peek_token().token != Token::EOF {
        return Err(format!("one expression expected, found more after {expr}"));
    }
    Ok(expr)
}

/// Problems every expression shares: parse, subqueries, windows, MEASURE()
/// and unknown qualifiers.
fn common(
    sql: &str,
    path: &str,
    known: &BTreeSet<String>,
    problems: &mut Vec<Problem>,
) -> Option<Scan> {
    if sql.trim().is_empty() {
        problems.push(Problem::at(path, "the expression is empty"));
        return None;
    }
    let expr = match parse_expr(sql) {
        Ok(e) => e,
        Err(e) => {
            problems.push(Problem::at(path, format!("not a SQL expression: {e}")));
            return None;
        }
    };
    let s = scan(&expr);
    if s.subquery {
        problems.push(Problem::at(
            path,
            "subqueries are not allowed; add the table as a join",
        ));
    }
    if s.window {
        problems.push(Problem::at(
            path,
            "window functions (OVER) are not supported",
        ));
    }
    if s.measure_call {
        problems.push(Problem::at(
            path,
            "MEASURE() is for queries over the view, not for its definition",
        ));
    }
    for q in &s.qualifiers {
        if !known.contains(&q.to_ascii_lowercase()) {
            problems.push(Problem::at(
                path,
                format!("{q} is neither source nor a join of this view"),
            ));
        }
    }
    for d in &s.deep {
        problems.push(Problem::at(
            path,
            format!("{d}: qualify columns as <source or join>.<column>"),
        ));
    }
    Some(s)
}

/// A filter, join condition or dimension: a row-level expression.
pub(super) fn row_expr(
    sql: &str,
    path: &str,
    known: &BTreeSet<String>,
    problems: &mut Vec<Problem>,
) {
    let Some(s) = common(sql, path, known, problems) else {
        return;
    };
    if let Some(agg) = s.aggregate {
        problems.push(Problem::at(
            path,
            format!("{agg} aggregates; only measures aggregate"),
        ));
    }
}

/// A measure: an expression with an aggregate.
pub(super) fn measure_expr(
    sql: &str,
    path: &str,
    known: &BTreeSet<String>,
    problems: &mut Vec<Problem>,
) {
    let Some(s) = common(sql, path, known, problems) else {
        return;
    };
    if s.aggregate.is_none() {
        problems.push(Problem::at(
            path,
            "a measure aggregates (SUM, COUNT, AVG, MIN, MAX, ...)",
        ));
    }
}

/// Whether a source is a query rather than a table name.
pub fn is_sql_source(raw: &str) -> bool {
    let word: String = raw
        .trim_start()
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    word.eq_ignore_ascii_case("select")
        || word.eq_ignore_ascii_case("with")
        || raw.trim_start().starts_with('(')
}

/// An identifier as the catalog spells it: unquoted names fold to lower case.
fn spelled(ident: &Ident) -> String {
    match ident.quote_style {
        Some(_) => ident.value.clone(),
        None => ident.value.to_ascii_lowercase(),
    }
}

fn parts_of(name: &ObjectName) -> Option<Vec<String>> {
    name.0.iter().map(|p| p.as_ident().map(spelled)).collect()
}

/// `[catalog, schema, table]` of a three-part table name (quoted parts keep
/// their case, unquoted ones fold to lower case, as in warehouse SQL).
pub fn canonical_table(raw: &str) -> Option<[String; 3]> {
    let mut parser = Parser::new(&DuckDbDialect {}).try_with_sql(raw).ok()?;
    let name = parser.parse_object_name(false).ok()?;
    if parser.peek_token().token != Token::EOF {
        return None;
    }
    parts_of(&name)?.try_into().ok()
}

/// Relations a query reads and the CTE names it declares.
#[derive(Default)]
struct Relations {
    names: Vec<ObjectName>,
    ctes: BTreeSet<String>,
}

impl Visitor for Relations {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        for cte in query.with.iter().flat_map(|w| &w.cte_tables) {
            self.ctes.insert(spelled(&cte.alias.name));
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<()> {
        self.names.push(relation.clone());
        ControlFlow::Continue(())
    }
}

/// A source: a three-part table name or one SELECT whose tables are named
/// in three parts. Adds the tables it reads to `sources`.
pub(super) fn source(
    raw: &str,
    path: &str,
    sources: &mut BTreeSet<String>,
    problems: &mut Vec<Problem>,
) {
    let raw = raw.trim();
    if raw.is_empty() {
        problems.push(Problem::at(
            path,
            "name a table (catalog.schema.table) or write a SELECT",
        ));
        return;
    }
    if !is_sql_source(raw) {
        match canonical_table(raw) {
            Some(parts) => {
                sources.insert(parts.join("."));
            }
            None => problems.push(Problem::at(
                path,
                format!("{raw} is not a three-part table name (catalog.schema.table)"),
            )),
        }
        return;
    }
    let statements = match Parser::parse_sql(&DuckDbDialect {}, raw) {
        Ok(s) => s,
        Err(e) => {
            problems.push(Problem::at(
                path,
                format!("the SQL source does not parse: {e}"),
            ));
            return;
        }
    };
    let [Statement::Query(query)] = statements.as_slice() else {
        problems.push(Problem::at(path, "a SQL source is exactly one SELECT"));
        return;
    };
    let mut relations = Relations::default();
    let _ = query.visit(&mut relations);
    for name in &relations.names {
        let Some(parts) = parts_of(name) else {
            problems.push(Problem::at(path, format!("{name} is not a table name")));
            continue;
        };
        match parts.as_slice() {
            [one] if relations.ctes.contains(one) => {}
            [_, _, _] => {
                sources.insert(parts.join("."));
            }
            _ => problems.push(Problem::at(
                path,
                format!("{name}: name tables in a SQL source as catalog.schema.table"),
            )),
        }
    }
    if relations.names.is_empty() {
        problems.push(Problem::at(path, "a SQL source reads at least one table"));
    }
}
