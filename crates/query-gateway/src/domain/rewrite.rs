//! The policy rewrite (P-AUTHZ-01, business-spec policies): every reference
//! to a mart whose source table has a row filter or column mask for the
//! caller - in FROM and JOIN, subqueries, CTEs, anywhere - becomes
//!
//! ```sql
//! (SELECT lake_policy_source."a" AS "a", <mask of b> AS "b", ...
//!    FROM <workspace db>.<mart> AS lake_policy_source
//!   WHERE <row filter>) AS <the reference's alias, else the mart name>
//! ```
//!
//! so the caller's own WHERE, GROUP BY and ORDER BY see masked values and
//! filtered rows only. Everything is built as sqlparser AST from the
//! compiled trees; caller text is never spliced into SQL.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Ident, ObjectName, Query, SelectItem, SetExpr, Statement, TableAlias, TableFactor, VisitMut,
    VisitorMut,
};
use sqlparser::dialect::ClickHouseDialect;
use sqlparser::parser::Parser;

use super::policy::{PolicyExpr, SOURCE_ALIAS, quoted, source_column, to_sql};
use super::sql::{SqlError, mart_name};

/// What the caller may see of one mart.
#[derive(Clone, Debug, PartialEq)]
pub struct MartRewrite {
    /// The mart's columns in table order.
    pub columns: Vec<String>,
    pub row_filter: Option<PolicyExpr>,
    /// Column -> the value the caller sees instead.
    pub column_masks: BTreeMap<String, PolicyExpr>,
}

/// Replace every reference to a mart in `marts` (keyed by mart name).
pub fn rewrite(
    statement: &mut Statement,
    database: &str,
    marts: &BTreeMap<String, MartRewrite>,
) -> Result<(), SqlError> {
    if marts.is_empty() {
        return Ok(());
    }
    let mut rewriter = Rewriter { database, marts };
    match statement.visit(&mut rewriter) {
        ControlFlow::Break(e) => Err(e),
        ControlFlow::Continue(()) => Ok(()),
    }
}

struct Rewriter<'a> {
    database: &'a str,
    marts: &'a BTreeMap<String, MartRewrite>,
}

impl VisitorMut for Rewriter<'_> {
    type Break = SqlError;

    // Post-order: the derived table replaces the reference after its
    // children were visited, so the mart reference inside it is never
    // rewritten again.
    fn post_visit_table_factor(&mut self, factor: &mut TableFactor) -> ControlFlow<SqlError> {
        let TableFactor::Table { name, .. } = factor else {
            return ControlFlow::Continue(());
        };
        let Some(rule) = mart_name(name, self.database).and_then(|m| self.marts.get(&m)) else {
            return ControlFlow::Continue(());
        };
        match governed(factor, self.database, rule) {
            Ok(derived) => {
                *factor = derived;
                ControlFlow::Continue(())
            }
            Err(e) => ControlFlow::Break(e),
        }
    }
}

/// The derived table standing in for one mart reference.
fn governed(
    factor: &TableFactor,
    database: &str,
    rule: &MartRewrite,
) -> Result<TableFactor, SqlError> {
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
        return Err(SqlError::Clause(
            "a table sample, version or hint on a mart with a row filter or column mask",
        ));
    };
    if !with_hints.is_empty() || !partitions.is_empty() || !index_hints.is_empty() {
        return Err(SqlError::Clause(
            "table hints on a mart with a row filter or column mask",
        ));
    }
    let mart = name
        .0
        .last()
        .and_then(|p| p.as_ident())
        .cloned()
        .ok_or_else(|| SqlError::Policy("a mart reference without a name".into()))?;
    let alias = match alias {
        Some(a) => a.clone(),
        None => TableAlias {
            name: mart.clone(),
            columns: vec![],
        },
    };
    Ok(TableFactor::Derived {
        lateral: false,
        subquery: masked_select(database, &mart, rule)?,
        alias: Some(alias),
    })
}

/// `SELECT <columns, masked> FROM <db>.<mart> AS lake_policy_source WHERE <filter>`.
/// The skeleton is a constant parsed once per call; only AST nodes go in.
fn masked_select(database: &str, mart: &Ident, rule: &MartRewrite) -> Result<Box<Query>, SqlError> {
    let skeleton = format!("SELECT 1 FROM lake_policy_mart AS {SOURCE_ALIAS}");
    let mut parsed = Parser::parse_sql(&ClickHouseDialect {}, &skeleton)
        .map_err(|e| SqlError::Policy(e.to_string()))?;
    let Some(Statement::Query(mut query)) = parsed.pop() else {
        return Err(SqlError::Policy(
            "the rewrite skeleton did not parse".into(),
        ));
    };
    let SetExpr::Select(select) = query.body.as_mut() else {
        return Err(SqlError::Policy(
            "the rewrite skeleton is not a SELECT".into(),
        ));
    };
    if rule.columns.is_empty() {
        return Err(SqlError::Policy(format!(
            "no columns known for mart {}",
            mart.value
        )));
    }
    let mut projection = Vec::with_capacity(rule.columns.len());
    for column in &rule.columns {
        let expr = match rule.column_masks.get(column) {
            Some(mask) => to_sql(mask).map_err(|e| SqlError::Policy(e.to_string()))?,
            None => source_column(column),
        };
        projection.push(SelectItem::ExprWithAlias {
            expr,
            alias: quoted(column),
        });
    }
    select.projection = projection;
    select.selection = match &rule.row_filter {
        Some(f) => Some(to_sql(f).map_err(|e| SqlError::Policy(e.to_string()))?),
        None => None,
    };
    let Some(TableFactor::Table { name, .. }) = select.from.first_mut().map(|t| &mut t.relation)
    else {
        return Err(SqlError::Policy("the rewrite skeleton has no table".into()));
    };
    // Qualified with the workspace database, so a CTE of the same name can
    // never stand in for the mart.
    *name = ObjectName::from(vec![Ident::new(database), mart.clone()]);
    Ok(query)
}

#[cfg(test)]
mod tests {
    use super::super::sql::parse;
    use super::*;
    use serde_json::json;

    const DB: &str = "ws_1";

    fn rule() -> MartRewrite {
        let region = json!({"op": "column", "name": "region"});
        let filter = json!({"op": "compare", "cmp": "=", "left": region, "right": {"op": "string", "value": "eu"}});
        MartRewrite {
            columns: vec!["id".into(), "region".into(), "email".into()],
            row_filter: Some(serde_json::from_value(filter).unwrap()),
            column_masks: BTreeMap::from([(
                "email".to_string(),
                serde_json::from_value(json!({"op": "string", "value": "***"})).unwrap(),
            )]),
        }
    }

    fn derived(alias: &str) -> String {
        format!(
            "(SELECT lake_policy_source.\"id\" AS \"id\", lake_policy_source.\"region\" AS \"region\", \
             '***' AS \"email\" FROM ws_1.m AS lake_policy_source \
             WHERE lake_policy_source.\"region\" = 'eu') AS {alias}"
        )
    }

    fn rewritten(sql: &str) -> String {
        let mut q = parse(sql, DB).unwrap();
        rewrite(
            &mut q.statement,
            DB,
            &BTreeMap::from([("m".to_string(), rule())]),
        )
        .unwrap();
        q.statement.to_string()
    }

    // covers("AC-POL-02")
    #[test]
    fn masked_columns_feed_the_callers_where_group_by_and_order_by() {
        let out = rewritten(
            "SELECT email, count() FROM m WHERE email = 'a@x' GROUP BY email ORDER BY email",
        );
        assert_eq!(
            out,
            format!(
                "SELECT email, count() FROM {} WHERE email = 'a@x' GROUP BY email ORDER BY email",
                derived("m")
            )
        );
    }

    // covers("AC-POL-01")
    #[test]
    fn every_reference_is_rewritten_joins_subqueries_ctes_and_aliases() {
        let join = rewritten("SELECT a.id FROM m AS a JOIN ws_1.m AS b ON a.id = b.id");
        assert_eq!(
            join,
            format!(
                "SELECT a.id FROM {} JOIN {} ON a.id = b.id",
                derived("a"),
                derived("b")
            )
        );
        let sub = rewritten("SELECT * FROM other WHERE id IN (SELECT id FROM m)");
        assert_eq!(
            sub,
            format!(
                "SELECT * FROM other WHERE id IN (SELECT id FROM {})",
                derived("m")
            )
        );
        let cte = rewritten("WITH x AS (SELECT * FROM m) SELECT sum(id) FROM x");
        assert_eq!(
            cte,
            format!(
                "WITH x AS (SELECT * FROM {}) SELECT sum(id) FROM x",
                derived("m")
            )
        );
        let nested = rewritten("SELECT * FROM (SELECT * FROM m) AS t");
        assert_eq!(
            nested,
            format!("SELECT * FROM (SELECT * FROM {}) AS t", derived("m"))
        );
        let untouched = rewritten("SELECT * FROM other");
        assert_eq!(untouched, "SELECT * FROM other");
    }

    #[test]
    fn refuses_a_mart_whose_columns_are_unknown() {
        let mut q = parse("SELECT * FROM m", DB).unwrap();
        let mut empty = rule();
        empty.columns.clear();
        let marts = BTreeMap::from([("m".to_string(), empty)]);
        assert!(matches!(
            rewrite(&mut q.statement, DB, &marts),
            Err(SqlError::Policy(_))
        ));
    }
}
