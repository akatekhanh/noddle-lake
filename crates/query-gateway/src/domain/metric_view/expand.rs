//! The expansion itself (see the module docs): one pass over the
//! statement's queries, innermost first, rewriting each SELECT that reads a
//! metric view.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, GroupByExpr,
    Ident, OrderBy, OrderByKind, Query, Select, SelectItem, SetExpr, Statement, TableFactor,
    VisitMut, VisitorMut, visit_expressions,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;

use super::prepared::{Prepared, prepare};
use super::{Defaults, MetricViewError, Views, cte_names, full_name, mentions_measure, spelled};

/// Stands for `MEASURE(<n>)` between the two substitution passes; parsed
/// SQL never holds a control character in an identifier.
const MARK: &str = "\u{1}lake_measure_";

type Flow = ControlFlow<MetricViewError>;

fn invalid(m: String) -> MetricViewError {
    MetricViewError::Invalid(m)
}

/// Expand every SELECT over a metric view in `views` (keyed by
/// `catalog.schema.name`). A statement that reads none and calls no
/// MEASURE() comes back as it was; one that does not parse too
/// (statement::check reports it).
pub fn expand(sql: &str, defaults: &Defaults, views: &Views) -> Result<String, MetricViewError> {
    if views.is_empty() && !mentions_measure(sql) {
        return Ok(sql.to_string());
    }
    let Ok(mut statements) = Parser::parse_sql(&DuckDbDialect {}, sql) else {
        return Ok(sql.to_string());
    };
    let (Some(mut statement), true) = (statements.pop(), statements.is_empty()) else {
        return Ok(sql.to_string());
    };
    if !matches!(statement, Statement::Query(_)) {
        return Ok(sql.to_string());
    }
    let mut prepared = BTreeMap::new();
    for (name, def) in views {
        prepared.insert(name.clone(), prepare(name, def)?);
    }
    let mut expander = Expander {
        defaults,
        views: &prepared,
        ctes: BTreeSet::new(),
        changed: false,
    };
    if let ControlFlow::Break(e) = statement.visit(&mut expander) {
        return Err(e);
    }
    no_measure_left(&statement)?;
    Ok(if expander.changed {
        statement.to_string()
    } else {
        sql.to_string()
    })
}

fn is_measure_call(f: &Function) -> bool {
    matches!(f.name.0.as_slice(), [p] if p.as_ident().is_some_and(|i| i.value.eq_ignore_ascii_case("measure")))
}

/// A MEASURE() outside a SELECT over a metric view.
fn no_measure_left(statement: &Statement) -> Result<(), MetricViewError> {
    let found = visit_expressions(statement, |e| match e {
        Expr::Function(f) if is_measure_call(f) => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    });
    match found {
        ControlFlow::Break(()) => Err(invalid(
            "MEASURE() reads a measure of a metric view; name the metric view in the FROM of the same SELECT".into(),
        )),
        ControlFlow::Continue(()) => Ok(()),
    }
}

struct Expander<'a> {
    defaults: &'a Defaults,
    views: &'a BTreeMap<String, Prepared>,
    ctes: BTreeSet<String>,
    changed: bool,
}

/// The metric view a SELECT reads: its name and what qualifies its columns.
struct Found {
    name: String,
    qualifiers: Vec<String>,
}

impl Expander<'_> {
    fn find(&self, select: &Select) -> Result<Option<Found>, MetricViewError> {
        let mut hits = Vec::new();
        for twj in &select.from {
            let factors =
                std::iter::once(&twj.relation).chain(twj.joins.iter().map(|j| &j.relation));
            for factor in factors {
                let TableFactor::Table {
                    name,
                    alias,
                    args: None,
                    version,
                    sample,
                    ..
                } = factor
                else {
                    continue;
                };
                let Some(full) = full_name(name, self.defaults, &self.ctes) else {
                    continue;
                };
                if !self.views.contains_key(&full) {
                    continue;
                }
                if version.is_some() || sample.is_some() {
                    return Err(invalid(format!(
                        "the metric view {full} takes no time travel or sample; its sources are read as they are now"
                    )));
                }
                let qualifier = match alias {
                    Some(a) => a.name.value.to_ascii_lowercase(),
                    None => name
                        .0
                        .last()
                        .and_then(|p| p.as_ident())
                        .map(spelled)
                        .unwrap_or_default()
                        .to_ascii_lowercase(),
                };
                hits.push(Found {
                    name: full,
                    qualifiers: vec![qualifier],
                });
            }
        }
        let alone = select.from.len() == 1 && select.from[0].joins.is_empty();
        match (hits.pop(), alone && hits.is_empty()) {
            (None, _) => Ok(None),
            (Some(found), true) => Ok(Some(found)),
            (Some(found), false) => Err(invalid(format!(
                "the metric view {} must be the only relation of its SELECT; join its result in an outer query",
                found.name
            ))),
        }
    }

    fn select(
        &mut self,
        select: &mut Select,
        order_by: Option<&mut OrderBy>,
    ) -> Result<(), MetricViewError> {
        let Some(found) = self.find(select)? else {
            return Ok(());
        };
        let p = &self.views[&found.name];
        let ctx = Ctx {
            view: &found.name,
            qualifiers: &found.qualifiers,
            p,
            outputs: outputs(&select.projection, p, &found.qualifiers),
        };
        for item in &mut select.projection {
            ctx.item(item)?;
        }
        for e in select
            .selection
            .iter_mut()
            .chain(select.having.iter_mut())
            .chain(select.qualify.iter_mut())
        {
            ctx.substitute(e)?;
        }
        if let GroupByExpr::Expressions(exprs, _) = &mut select.group_by {
            for e in exprs {
                ctx.substitute(e)?;
            }
        }
        if let Some(OrderBy {
            kind: OrderByKind::Expressions(list),
            ..
        }) = order_by
        {
            for o in list {
                ctx.substitute(&mut o.expr)?;
            }
        }
        select.selection = match (p.filter.clone(), select.selection.take()) {
            (Some(f), Some(w)) => Some(Expr::BinaryOp {
                left: Box::new(Expr::Nested(Box::new(f))),
                op: BinaryOperator::And,
                right: Box::new(Expr::Nested(Box::new(w))),
            }),
            (f, w) => f.or(w),
        };
        select.from = vec![p.from.clone()];
        self.changed = true;
        Ok(())
    }

    fn set_expr(
        &mut self,
        body: &mut SetExpr,
        order_by: Option<&mut OrderBy>,
    ) -> Result<(), MetricViewError> {
        match body {
            SetExpr::Select(select) => self.select(select, order_by),
            SetExpr::SetOperation { left, right, .. } => {
                self.set_expr(left, None)?;
                self.set_expr(right, None)
            }
            _ => Ok(()),
        }
    }
}

impl VisitorMut for Expander<'_> {
    type Break = MetricViewError;

    fn pre_visit_query(&mut self, query: &mut Query) -> Flow {
        cte_names(query, &mut self.ctes);
        ControlFlow::Continue(())
    }

    // Post-order: inner queries (subqueries, CTEs) are expanded first, and
    // the relations put in here are never visited again.
    fn post_visit_query(&mut self, query: &mut Query) -> Flow {
        let Query { body, order_by, .. } = query;
        match self.set_expr(body, order_by.as_mut()) {
            Ok(()) => ControlFlow::Continue(()),
            Err(e) => ControlFlow::Break(e),
        }
    }
}

/// Lower-case names the SELECT's items are known by: explicit aliases, and
/// the implicit name of a bare dimension or MEASURE(<name>).
fn outputs(projection: &[SelectItem], p: &Prepared, qualifiers: &[String]) -> BTreeSet<String> {
    projection
        .iter()
        .filter_map(|item| match item {
            SelectItem::ExprWithAlias { alias, .. } => Some(alias.value.to_ascii_lowercase()),
            SelectItem::UnnamedExpr(e) => {
                implicit_name(e, p, qualifiers).map(|n| n.to_ascii_lowercase())
            }
            _ => None,
        })
        .collect()
}

/// The measure name MEASURE(...) reads, as written.
fn measure_arg(f: &Function, qualifiers: &[String]) -> Option<String> {
    let FunctionArguments::List(list) = &f.args else {
        return None;
    };
    match list.args.as_slice() {
        [FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::Identifier(m)))] => Some(m.value.clone()),
        [FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::CompoundIdentifier(parts)))] => {
            match parts.as_slice() {
                [q, m] if qualifiers.contains(&q.value.to_ascii_lowercase()) => {
                    Some(m.value.clone())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The column name a bare dimension or MEASURE(<name>) item gets.
fn implicit_name(e: &Expr, p: &Prepared, qualifiers: &[String]) -> Option<String> {
    let dimension = |id: &Ident| {
        p.dimensions
            .contains_key(&id.value.to_ascii_lowercase())
            .then(|| id.value.clone())
    };
    match e {
        Expr::Identifier(id) => dimension(id),
        Expr::CompoundIdentifier(parts) => match parts.as_slice() {
            [q, id] if qualifiers.contains(&q.value.to_ascii_lowercase()) => dimension(id),
            _ => None,
        },
        Expr::Function(f) if is_measure_call(f) => measure_arg(f, qualifiers),
        _ => None,
    }
}

/// `e` as one operand: parenthesized unless it already is one.
fn operand(e: &Expr) -> Expr {
    match e {
        Expr::Identifier(_)
        | Expr::CompoundIdentifier(_)
        | Expr::Function(_)
        | Expr::Value(_)
        | Expr::Nested(_) => e.clone(),
        other => Expr::Nested(Box::new(other.clone())),
    }
}

struct Ctx<'a> {
    view: &'a str,
    qualifiers: &'a [String],
    p: &'a Prepared,
    outputs: BTreeSet<String>,
}

impl Ctx<'_> {
    fn item(&self, item: &mut SelectItem) -> Result<(), MetricViewError> {
        match item {
            SelectItem::UnnamedExpr(e) => {
                let name = implicit_name(e, self.p, self.qualifiers);
                self.substitute(e)?;
                if let Some(n) = name {
                    *item = SelectItem::ExprWithAlias {
                        expr: e.clone(),
                        alias: Ident::with_quote('"', n),
                    };
                }
                Ok(())
            }
            SelectItem::ExprWithAlias { expr, .. } => self.substitute(expr),
            _ => Err(invalid(format!(
                "SELECT * does not read the metric view {}; name its dimensions and MEASURE(<measure>)",
                self.view
            ))),
        }
    }

    /// MEASURE() calls, then dimension names, in one expression of the SELECT.
    fn substitute(&self, e: &mut Expr) -> Result<(), MetricViewError> {
        let mut marks = Marks {
            ctx: self,
            depth: 0,
            measures: Vec::new(),
        };
        if let ControlFlow::Break(err) = e.visit(&mut marks) {
            return Err(err);
        }
        let mut columns = Columns {
            ctx: self,
            depth: 0,
            measures: &marks.measures,
        };
        match e.visit(&mut columns) {
            ControlFlow::Break(err) => Err(err),
            ControlFlow::Continue(()) => Ok(()),
        }
    }

    /// The expression a column reference of the SELECT stands for.
    fn column(
        &self,
        id: &Ident,
        measures: &[Expr],
        output_ok: bool,
    ) -> Result<Option<Expr>, MetricViewError> {
        if let Some(i) = id
            .value
            .strip_prefix(MARK)
            .and_then(|i| i.parse::<usize>().ok())
        {
            return Ok(measures.get(i).map(operand));
        }
        let lower = id.value.to_ascii_lowercase();
        if let Some(d) = self.p.dimensions.get(&lower) {
            return Ok(Some(operand(d)));
        }
        if output_ok && self.outputs.contains(&lower) {
            return Ok(None);
        }
        if self.p.measures.contains_key(&lower) {
            return Err(invalid(format!(
                "{} is a measure of the metric view {}; read it as MEASURE({})",
                id.value, self.view, id.value
            )));
        }
        Err(invalid(format!(
            "{} is not a dimension of the metric view {}",
            id.value, self.view
        )))
    }
}

/// Pass 1: MEASURE(<name>) -> a mark (pre-order, this SELECT's level only).
struct Marks<'a> {
    ctx: &'a Ctx<'a>,
    depth: usize,
    measures: Vec<Expr>,
}

impl VisitorMut for Marks<'_> {
    type Break = MetricViewError;

    fn pre_visit_query(&mut self, _q: &mut Query) -> Flow {
        self.depth += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _q: &mut Query) -> Flow {
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, e: &mut Expr) -> Flow {
        let Expr::Function(f) = e else {
            return ControlFlow::Continue(());
        };
        if self.depth > 0 || !is_measure_call(f) {
            return ControlFlow::Continue(());
        }
        let view = self.ctx.view;
        let Some(name) = measure_arg(f, self.ctx.qualifiers) else {
            return ControlFlow::Break(invalid(format!(
                "MEASURE() takes one measure name of the metric view {view}"
            )));
        };
        let Some(m) = self.ctx.p.measures.get(&name.to_ascii_lowercase()) else {
            return ControlFlow::Break(invalid(format!(
                "{name} is not a measure of the metric view {view}"
            )));
        };
        *e = Expr::Identifier(Ident::new(format!("{MARK}{}", self.measures.len())));
        self.measures.push(m.clone());
        ControlFlow::Continue(())
    }
}

/// Pass 2: marks and dimension names -> expressions (post-order, so what
/// goes in is never visited again).
struct Columns<'a> {
    ctx: &'a Ctx<'a>,
    depth: usize,
    measures: &'a [Expr],
}

impl Columns<'_> {
    fn replacement(&self, e: &Expr) -> Result<Option<Expr>, MetricViewError> {
        match e {
            Expr::Identifier(id) => self.ctx.column(id, self.measures, true),
            Expr::CompoundIdentifier(parts) => match parts.as_slice() {
                [q, id] if self.ctx.qualifiers.contains(&q.value.to_ascii_lowercase()) => {
                    self.ctx.column(id, self.measures, false)
                }
                _ => Err(invalid(format!(
                    "{}: a query over the metric view {} names its dimensions, qualified with {} at most",
                    parts
                        .iter()
                        .map(|p| p.value.as_str())
                        .collect::<Vec<_>>()
                        .join("."),
                    self.ctx.view,
                    self.ctx.qualifiers.join(" or ")
                ))),
            },
            _ => Ok(None),
        }
    }
}

impl VisitorMut for Columns<'_> {
    type Break = MetricViewError;

    fn pre_visit_query(&mut self, _q: &mut Query) -> Flow {
        self.depth += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _q: &mut Query) -> Flow {
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, e: &mut Expr) -> Flow {
        if self.depth > 0 {
            return ControlFlow::Continue(());
        }
        match self.replacement(e) {
            Ok(Some(r)) => {
                *e = r;
                ControlFlow::Continue(())
            }
            Ok(None) => ControlFlow::Continue(()),
            Err(err) => ControlFlow::Break(err),
        }
    }
}
