//! The policy rewrite for foreign tables on a SQL warehouse (ADR-032,
//! P-AUTHZ-01): a foreign table is read live from its remote database, so
//! its row filter and column masks cannot be applied by the catalog at
//! load time; the checked statement (domain::statement) is rewritten
//! instead. Every reference to a governed foreign table - in FROM and JOIN,
//! subqueries, CTEs, anywhere - becomes
//!
//! ```sql
//! (SELECT lake_policy_source."a" AS "a", <mask of b> AS "b", ...
//!    FROM "lake_<catalog>"."<schema>"."<table>" AS lake_policy_source
//!   WHERE <row filter>) AS <the reference's alias, else the table name>
//! ```
//!
//! as the serving rewrite does for marts (domain::rewrite), in DuckDB's
//! dialect. Built as sqlparser AST from the compiled trees; caller text is
//! never spliced into SQL.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Ident, ObjectName, Query, SelectItem, SetExpr, Statement, TableAlias, TableFactor, VisitMut,
    VisitorMut,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;

use super::policy::{PolicyExpr, SOURCE_ALIAS, quoted, source_column, to_sql};
use super::statement::alias;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FederationSqlError {
    #[error("the checked statement does not parse again: {0}")]
    Parse(String),
    #[error("{0} is not allowed on a foreign table with a row filter or column mask")]
    Clause(&'static str),
    #[error("the policy rewrite failed: {0}")]
    Policy(String),
}

/// What the caller may see of one foreign table.
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignRule {
    /// The table's cached columns in order.
    pub columns: Vec<String>,
    pub row_filter: Option<PolicyExpr>,
    /// Column -> the value the caller sees instead.
    pub column_masks: BTreeMap<String, PolicyExpr>,
}

/// The engine name of a table: `[lake_<catalog>, schema, table]`.
pub fn engine_name(full_name: &str) -> Option<[String; 3]> {
    let mut parts = full_name.splitn(3, '.');
    let (c, s, t) = (parts.next()?, parts.next()?, parts.next()?);
    Some([alias(c), s.to_string(), t.to_string()])
}

/// Rewrite every reference to a table in `rules` (keyed by engine name) in
/// a checked warehouse statement; returns the SQL to run.
pub fn govern(
    sql: &str,
    rules: &BTreeMap<[String; 3], ForeignRule>,
) -> Result<String, FederationSqlError> {
    if rules.is_empty() {
        return Ok(sql.to_string());
    }
    let parsed = Parser::parse_sql(&DuckDbDialect {}, sql)
        .map_err(|e| FederationSqlError::Parse(e.to_string()))?;
    let [mut statement] = <[Statement; 1]>::try_from(parsed)
        .map_err(|_| FederationSqlError::Parse("not one statement".into()))?;
    let mut rewriter = Rewriter { rules };
    if let ControlFlow::Break(e) = statement.visit(&mut rewriter) {
        return Err(e);
    }
    Ok(statement.to_string())
}

struct Rewriter<'a> {
    rules: &'a BTreeMap<[String; 3], ForeignRule>,
}

fn key_of(name: &ObjectName) -> Option<[String; 3]> {
    let parts: Vec<String> = name
        .0
        .iter()
        .map(|p| p.as_ident().map(|i| i.value.clone()))
        .collect::<Option<_>>()?;
    <[String; 3]>::try_from(parts).ok()
}

impl VisitorMut for Rewriter<'_> {
    type Break = FederationSqlError;

    // Post-order: the derived table replaces the reference after its
    // children were visited, so the reference inside it is never
    // rewritten again.
    fn post_visit_table_factor(
        &mut self,
        factor: &mut TableFactor,
    ) -> ControlFlow<FederationSqlError> {
        let TableFactor::Table { name, .. } = factor else {
            return ControlFlow::Continue(());
        };
        let Some(rule) = key_of(name).and_then(|k| self.rules.get(&k)) else {
            return ControlFlow::Continue(());
        };
        match governed(factor, rule) {
            Ok(derived) => {
                *factor = derived;
                ControlFlow::Continue(())
            }
            Err(e) => ControlFlow::Break(e),
        }
    }
}

/// The derived table standing in for one reference.
fn governed(factor: &TableFactor, rule: &ForeignRule) -> Result<TableFactor, FederationSqlError> {
    let TableFactor::Table {
        name,
        alias,
        args: None,
        with_hints,
        version: None,
        with_ordinality: false,
        partitions,
        json_path: None,
        sample: None,
        index_hints,
    } = factor
    else {
        return Err(FederationSqlError::Clause(
            "a table sample, version or hint",
        ));
    };
    if !with_hints.is_empty() || !partitions.is_empty() || !index_hints.is_empty() {
        return Err(FederationSqlError::Clause("a table hint"));
    }
    let table = name
        .0
        .last()
        .and_then(|p| p.as_ident())
        .cloned()
        .ok_or_else(|| FederationSqlError::Policy("a reference without a name".into()))?;
    let alias = match alias {
        Some(a) => a.clone(),
        None => TableAlias {
            name: Ident::with_quote('"', table.value.clone()),
            columns: vec![],
        },
    };
    Ok(TableFactor::Derived {
        lateral: false,
        subquery: masked_select(name, rule)?,
        alias: Some(alias),
    })
}

/// `SELECT <columns, masked> FROM <name> AS lake_policy_source WHERE <filter>`.
fn masked_select(name: &ObjectName, rule: &ForeignRule) -> Result<Box<Query>, FederationSqlError> {
    let policy = |e: String| FederationSqlError::Policy(e);
    let skeleton = format!("SELECT 1 FROM lake_policy_table AS {SOURCE_ALIAS}");
    let mut parsed =
        Parser::parse_sql(&DuckDbDialect {}, &skeleton).map_err(|e| policy(e.to_string()))?;
    let Some(Statement::Query(mut query)) = parsed.pop() else {
        return Err(policy("the rewrite skeleton did not parse".into()));
    };
    let SetExpr::Select(select) = query.body.as_mut() else {
        return Err(policy("the rewrite skeleton is not a SELECT".into()));
    };
    if rule.columns.is_empty() {
        return Err(policy(format!("no columns known for {name}")));
    }
    let mut projection = Vec::with_capacity(rule.columns.len());
    for column in &rule.columns {
        let expr = match rule.column_masks.get(column) {
            Some(mask) => to_sql(mask).map_err(|e| policy(e.to_string()))?,
            None => source_column(column),
        };
        projection.push(SelectItem::ExprWithAlias {
            expr,
            alias: quoted(column),
        });
    }
    select.projection = projection;
    select.selection = match &rule.row_filter {
        Some(f) => Some(to_sql(f).map_err(|e| policy(e.to_string()))?),
        None => None,
    };
    let Some(TableFactor::Table { name: from, .. }) =
        select.from.first_mut().map(|t| &mut t.relation)
    else {
        return Err(policy("the rewrite skeleton has no table".into()));
    };
    *from = name.clone();
    Ok(query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::statement::{Defaults, check};
    use serde_json::json;

    fn rule() -> ForeignRule {
        let region = json!({"op": "column", "name": "region"});
        let filter = json!({"op": "compare", "cmp": "=", "left": region, "right": {"op": "string", "value": "eu"}});
        ForeignRule {
            columns: vec!["id".into(), "region".into(), "email".into()],
            row_filter: Some(serde_json::from_value(filter).unwrap()),
            column_masks: BTreeMap::from([(
                "email".to_string(),
                serde_json::from_value(json!({"op": "string", "value": "***"})).unwrap(),
            )]),
        }
    }

    fn governed_sql(sql: &str) -> String {
        let defaults = Defaults {
            catalog: Some("shop".into()),
            schema: Some("public".into()),
        };
        let checked = check(sql, &defaults, &[]).unwrap();
        let key = engine_name("shop.public.customers").unwrap();
        govern(&checked.sql, &BTreeMap::from([(key, rule())])).unwrap()
    }

    #[test]
    fn masks_and_filters_every_reference() {
        let out = governed_sql(
            "SELECT c.email FROM customers c JOIN orders o ON o.cid = c.id WHERE c.id IN (SELECT id FROM customers)",
        );
        assert_eq!(out.matches("AS lake_policy_source").count(), 2, "{out}");
        assert!(out.contains("'***' AS \"email\""), "{out}");
        assert!(
            out.contains("WHERE lake_policy_source.\"region\" = 'eu'"),
            "{out}"
        );
        assert!(out.contains(") AS c"), "{out}");
        assert!(
            out.contains("\"lake_shop\".\"public\".\"orders\" AS o"),
            "{out}"
        );
    }

    #[test]
    fn untouched_without_rules() {
        assert_eq!(govern("SELECT 1", &BTreeMap::new()).unwrap(), "SELECT 1");
    }
}
