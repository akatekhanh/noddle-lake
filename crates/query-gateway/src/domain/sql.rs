//! The only statements the gateway runs: one SELECT over marts of the
//! caller's workspace. Parsed with sqlparser (ClickHouse dialect); the
//! re-rendered AST is what runs, so what was checked is what executes.

use sqlparser::ast::{ObjectName, Query, Statement, TableFactor, Visit, Visitor};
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
    #[error("{0} is not a mart of this workspace")]
    OutsideWorkspace(String),
}

/// A checked serving query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServingQuery {
    /// The statement as it will run.
    pub sql: String,
    /// Every table name it references (unqualified). CTE names may be here
    /// too: a name that is not a mart is not served.
    pub tables: BTreeSet<String>,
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
    };
    if let ControlFlow::Break(e) = statement.visit(&mut refs) {
        return Err(e);
    }
    Ok(ServingQuery {
        sql: statement.to_string(),
        tables: refs.tables,
    })
}

struct References<'a> {
    database: &'a str,
    tables: BTreeSet<String>,
}

impl Visitor for References<'_> {
    type Break = SqlError;

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<SqlError> {
        if query.settings.is_some() {
            return ControlFlow::Break(SqlError::Clause("SETTINGS"));
        }
        if query.format_clause.is_some() {
            return ControlFlow::Break(SqlError::Clause("FORMAT"));
        }
        ControlFlow::Continue(())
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
        let mut parts = Vec::new();
        for part in &relation.0 {
            let Some(ident) = part.as_ident() else {
                return ControlFlow::Break(SqlError::TableFunction);
            };
            parts.push(ident.value.clone());
        }
        match parts.as_slice() {
            [table] => self.tables.insert(table.clone()),
            [db, table] if db == self.database => self.tables.insert(table.clone()),
            _ => return ControlFlow::Break(SqlError::OutsideWorkspace(relation.to_string())),
        };
        ControlFlow::Continue(())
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
    }
}
