//! The only statements the gateway runs: one SELECT over marts of the
//! caller's workspace. Parsed with sqlparser (ClickHouse dialect); the
//! re-rendered AST (after the policy rewrite) is what runs, so what was
//! checked is what executes. Every node is checked by `guard` as well, so
//! no table is read other than through a FROM or JOIN reference.

use super::guard;
use sqlparser::ast::{Expr, ObjectName, Query, Statement, TableFactor, Visit, Visitor};
use sqlparser::dialect::ClickHouseDialect;
use sqlparser::parser::Parser;
use std::collections::BTreeSet;
use std::ops::ControlFlow;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SqlError {
    #[error("the query does not parse: {0}")]
    Parse(String),
    #[error("send exactly one statement")]
    NotOneStatement,
    #[error("only SELECT queries are served")]
    NotSelect,
    #[error("{0} is not allowed in a serving query")]
    Clause(&'static str),
    #[error("table functions are not allowed in a serving query")]
    TableFunction,
    #[error("the function {0} is not allowed in a serving query")]
    Function(String),
    #[error("IN takes a list of values or a subquery; a bare name there reads a table")]
    TableOperand,
    #[error("{0} is not a mart of this workspace")]
    OutsideWorkspace(String),
    #[error("backslashes are not allowed in a serving query")]
    Backslash,
    /// The policy rewrite could not be built (a server-side fault).
    #[error("the policy rewrite failed: {0}")]
    Policy(String),
}

/// A checked serving query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServingQuery {
    /// The parsed statement; the policy rewrite changes it before it runs.
    pub statement: Statement,
    /// The statement as parsed, rendered.
    pub sql: String,
    /// Every table name it references (unqualified). CTE names may be here
    /// too: a name that is neither a mart nor a CTE is not served.
    pub tables: BTreeSet<String>,
    /// Names the statement defines with WITH.
    pub ctes: BTreeSet<String>,
}

/// The mart a relation names: a bare name, or one qualified with `database`.
pub fn mart_name(relation: &ObjectName, database: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in &relation.0 {
        parts.push(part.as_ident()?.value.clone());
    }
    match parts.as_slice() {
        [table] => Some(table.clone()),
        [db, table] if db == database => Some(table.clone()),
        _ => None,
    }
}

/// The statement as it will run. ClickHouse reads backslash escapes in
/// quoted strings and names that the renderer does not write, so a rendered
/// backslash could change what the engine parses: refuse it.
pub fn render(statement: &Statement) -> Result<String, SqlError> {
    let sql = statement.to_string();
    if sql.contains('\\') {
        return Err(SqlError::Backslash);
    }
    Ok(sql)
}

/// Parses `sql`; table names may be bare or qualified with `database`.
pub fn parse(sql: &str, database: &str) -> Result<ServingQuery, SqlError> {
    let statements = Parser::parse_sql(&ClickHouseDialect {}, sql)
        .map_err(|e| SqlError::Parse(e.to_string()))?;
    let [statement] = statements.as_slice() else {
        return Err(SqlError::NotOneStatement);
    };
    let Statement::Query(_) = statement else {
        return Err(SqlError::NotSelect);
    };
    let mut refs = References {
        database,
        tables: BTreeSet::new(),
        ctes: BTreeSet::new(),
    };
    if let ControlFlow::Break(e) = statement.visit(&mut refs) {
        return Err(e);
    }
    Ok(ServingQuery {
        sql: render(statement)?,
        statement: statement.clone(),
        tables: refs.tables,
        ctes: refs.ctes,
    })
}

struct References<'a> {
    database: &'a str,
    tables: BTreeSet<String>,
    ctes: BTreeSet<String>,
}

impl Visitor for References<'_> {
    type Break = SqlError;

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<SqlError> {
        if let Err(e) = guard::check_query(query) {
            return ControlFlow::Break(e);
        }
        for cte in query.with.iter().flat_map(|w| &w.cte_tables) {
            self.ctes.insert(cte.alias.name.value.clone());
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<SqlError> {
        match guard::check_expr(expr) {
            Ok(()) => ControlFlow::Continue(()),
            Err(e) => ControlFlow::Break(e),
        }
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<SqlError> {
        match factor {
            TableFactor::Table { args: None, .. }
            | TableFactor::Derived { .. }
            | TableFactor::NestedJoin { .. } => ControlFlow::Continue(()),
            _ => ControlFlow::Break(SqlError::TableFunction),
        }
    }

    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<SqlError> {
        if relation.0.iter().any(|p| p.as_ident().is_none()) {
            return ControlFlow::Break(SqlError::TableFunction);
        }
        match mart_name(relation, self.database) {
            Some(table) => {
                self.tables.insert(table);
                ControlFlow::Continue(())
            }
            None => ControlFlow::Break(SqlError::OutsideWorkspace(relation.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "ws_1";

    fn tables(sql: &str) -> Vec<String> {
        parse(sql, DB).unwrap().tables.into_iter().collect()
    }

    #[test]
    fn collects_every_referenced_table() {
        assert_eq!(tables("SELECT * FROM sales"), vec!["sales"]);
        assert_eq!(
            tables("SELECT a.x FROM ws_1.a JOIN b ON a.id = b.id WHERE a.x IN (SELECT x FROM c)"),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            tables("WITH t AS (SELECT * FROM m) SELECT count() FROM t"),
            vec!["m", "t"]
        );
        assert!(parse("SELECT 1", DB).unwrap().tables.is_empty());
    }

    #[test]
    fn refuses_anything_but_one_plain_select() {
        let cases = [
            ("INSERT INTO m VALUES (1)", SqlError::NotSelect),
            ("DROP TABLE m", SqlError::NotSelect),
            ("SELECT 1; SELECT 2", SqlError::NotOneStatement),
            (
                "SELECT * FROM system.users",
                SqlError::OutsideWorkspace("system.users".into()),
            ),
            (
                "SELECT * FROM ws_2.m",
                SqlError::OutsideWorkspace("ws_2.m".into()),
            ),
            ("SELECT * FROM numbers(10)", SqlError::TableFunction),
            (
                "SELECT * FROM url('http://x', CSV)",
                SqlError::TableFunction,
            ),
            (
                "SELECT * FROM m SETTINGS max_threads = 1",
                SqlError::Clause("SETTINGS"),
            ),
            ("SELECT * FROM m FORMAT CSV", SqlError::Clause("FORMAT")),
        ];
        for (sql, expected) in cases {
            assert_eq!(parse(sql, DB), Err(expected), "{sql}");
        }
        assert!(matches!(parse("SELEC 1", DB), Err(SqlError::Parse(_))));
        assert_eq!(
            parse(r"SELECT * FROM m WHERE v = 'a\\'", DB),
            Err(SqlError::Backslash)
        );
    }

    #[test]
    fn knows_cte_names() {
        let q = parse("WITH t AS (SELECT * FROM m) SELECT * FROM t", DB).unwrap();
        assert_eq!(q.ctes.into_iter().collect::<Vec<_>>(), vec!["t"]);
    }
}
