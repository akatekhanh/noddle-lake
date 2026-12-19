//! A metric view definition parsed into AST parts: the FROM it stands for
//! (source and joins), its filter, dimensions and measures.

use std::collections::BTreeMap;

use sqlparser::ast::{
    Expr, Ident, Join, JoinConstraint, JoinOperator, ObjectName, ObjectNamePart, SetExpr,
    Statement, TableAlias, TableFactor, TableWithJoins,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::Token;

use super::{JoinDef, MetricViewDef, MetricViewError, spelled};

/// The alias of the view's own source.
pub const SOURCE_ALIAS: &str = "source";

pub(super) struct Prepared {
    pub from: TableWithJoins,
    pub filter: Option<Expr>,
    /// Lower-case name -> expression.
    pub dimensions: BTreeMap<String, Expr>,
    pub measures: BTreeMap<String, Expr>,
}

/// One SQL expression, nothing after it.
pub(super) fn parse_expr(sql: &str) -> Result<Expr, String> {
    let mut parser = Parser::new(&DuckDbDialect {})
        .try_with_sql(sql)
        .map_err(|e| e.to_string())?;
    let expr = parser.parse_expr().map_err(|e| e.to_string())?;
    if parser.peek_token().token != Token::EOF {
        return Err(format!("more than one expression in {sql:?}"));
    }
    Ok(expr)
}

fn alias(name: &str) -> TableAlias {
    TableAlias {
        name: Ident::with_quote('"', name),
        columns: vec![],
    }
}

/// Whether a source is a query rather than a table name (as lake-catalog
/// decides it when the definition is saved).
fn is_sql_source(raw: &str) -> bool {
    let t = raw.trim_start();
    let word: String = t.chars().take_while(char::is_ascii_alphabetic).collect();
    word.eq_ignore_ascii_case("select") || word.eq_ignore_ascii_case("with") || t.starts_with('(')
}

/// A table factor for `catalog.schema.table AS "<as_name>"`: a skeleton
/// parsed once, its name and alias replaced by AST nodes.
fn table_factor(raw: &str, as_name: &str) -> Result<TableFactor, String> {
    let mut parser = Parser::new(&DuckDbDialect {})
        .try_with_sql(raw)
        .map_err(|e| e.to_string())?;
    let parsed = parser.parse_object_name(false).map_err(|e| e.to_string())?;
    if parser.peek_token().token != Token::EOF {
        return Err(format!("{raw} is not a table name"));
    }
    let parts: Vec<ObjectNamePart> = parsed
        .0
        .iter()
        .map(|p| {
            p.as_ident()
                .map(|i| ObjectNamePart::Identifier(Ident::with_quote('"', spelled(i))))
        })
        .collect::<Option<_>>()
        .filter(|parts: &Vec<ObjectNamePart>| parts.len() == 3)
        .ok_or_else(|| format!("{raw} is not a three-part table name"))?;
    let mut skeleton = Parser::parse_sql(&DuckDbDialect {}, "SELECT 1 FROM lake_metric_source")
        .map_err(|e| e.to_string())?;
    let Some(Statement::Query(mut query)) = skeleton.pop() else {
        return Err("the source skeleton did not parse".into());
    };
    let SetExpr::Select(select) = query.body.as_mut() else {
        return Err("the source skeleton is not a SELECT".into());
    };
    let mut factor = select
        .from
        .pop()
        .map(|t| t.relation)
        .ok_or("the source skeleton has no table")?;
    if let TableFactor::Table { name, alias: a, .. } = &mut factor {
        *name = ObjectName(parts);
        *a = Some(alias(as_name));
    }
    Ok(factor)
}

/// The relation a source stands for, aliased `as_name`.
fn relation(raw: &str, as_name: &str) -> Result<TableFactor, String> {
    if !is_sql_source(raw) {
        return table_factor(raw.trim(), as_name);
    }
    let mut statements = Parser::parse_sql(&DuckDbDialect {}, raw).map_err(|e| e.to_string())?;
    match (statements.pop(), statements.is_empty()) {
        (Some(Statement::Query(subquery)), true) => Ok(TableFactor::Derived {
            lateral: false,
            subquery,
            alias: Some(alias(as_name)),
        }),
        _ => Err("a SQL source is exactly one SELECT".into()),
    }
}

fn join(j: &JoinDef) -> Result<Join, String> {
    let constraint = match (&j.on, j.using.as_slice()) {
        (Some(on), []) => JoinConstraint::On(parse_expr(on)?),
        (None, using) if !using.is_empty() => JoinConstraint::Using(
            using
                .iter()
                .map(|c| ObjectName(vec![ObjectNamePart::Identifier(Ident::new(c))]))
                .collect(),
        ),
        _ => return Err(format!("join {} has neither on nor using", j.name)),
    };
    Ok(Join {
        relation: relation(&j.source, &j.name)?,
        global: false,
        join_operator: JoinOperator::LeftOuter(constraint),
    })
}

fn flat(joins: &[JoinDef], out: &mut Vec<Join>) -> Result<(), String> {
    for j in joins {
        out.push(join(j)?);
        flat(&j.joins, out)?;
    }
    Ok(())
}

fn fields(list: &[super::FieldDef]) -> Result<BTreeMap<String, Expr>, String> {
    list.iter()
        .map(|f| Ok((f.name.to_ascii_lowercase(), parse_expr(&f.expr)?)))
        .collect()
}

/// Parse a stored definition; a failure names the view (it was valid when
/// saved, so this is never the caller's mistake).
pub(super) fn prepare(name: &str, def: &MetricViewDef) -> Result<Prepared, MetricViewError> {
    let bad = |e: String| MetricViewError::Definition(name.to_string(), e);
    let mut joins = Vec::new();
    flat(&def.joins, &mut joins).map_err(bad)?;
    Ok(Prepared {
        from: TableWithJoins {
            relation: relation(&def.source, SOURCE_ALIAS).map_err(bad)?,
            joins,
        },
        filter: def
            .filter
            .as_deref()
            .filter(|f| !f.trim().is_empty())
            .map(parse_expr)
            .transpose()
            .map_err(bad)?,
        dimensions: fields(&def.dimensions).map_err(bad)?,
        measures: fields(&def.measures).map_err(bad)?,
    })
}
