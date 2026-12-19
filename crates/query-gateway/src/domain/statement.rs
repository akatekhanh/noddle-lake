//! Warehouse statements (business-spec warehouse_queries): exactly one
//! read-only query over lake tables. Parsed with sqlparser (DuckDB dialect);
//! the re-rendered AST is what runs, so what was checked is what executes.
//!
//! - Read-only: anything but a query (INSERT, MERGE, CREATE, COPY, SET,
//!   ATTACH, PRAGMA ...) is refused; writes run as jobs.
//! - Every table a query names is resolved to `catalog.schema.table` (bare
//!   and two-part names take the request's catalog and schema) and rewritten
//!   to the catalog's attachment, so the engine reads nothing but the
//!   catalog's tables, each loaded as the caller (USE CATALOG, USE SCHEMA,
//!   SELECT and the policy rule are the catalog's checks).
//! - Table functions (`read_parquet`, `query`, ...) are refused: they read
//!   storage by path, around the catalog. The one exception is
//!   `vector_search(...)` (phase 14), which lake-worker's ai_sql answers
//!   through the AI gateway as the caller before the engine runs.
//! - Named parameters (`:name` or `$name`) become literals in the AST.

use sqlparser::ast::{
    CastKind, Expr, Ident, ObjectName, ObjectNamePart, Query, Statement, TableFactor, Value,
    VisitMut, VisitorMut,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

/// Prefix of the engine alias each catalog is attached as (DuckDB reserves
/// some database names, `system` among them, which is also a catalog).
pub const ALIAS_PREFIX: &str = "lake_";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StatementError {
    #[error("the statement does not parse: {0}")]
    Parse(String),
    #[error("send exactly one statement")]
    NotOneStatement,
    #[error(
        "INVALID_PARAMETER_VALUE: a SQL warehouse runs read-only statements; {0} writes or changes state - run it as a job"
    )]
    NotReadOnly(String),
    #[error("table functions are not allowed on a SQL warehouse; read tables through the catalog")]
    TableFunction,
    #[error("{0} names no catalog; qualify it as catalog.schema.table or set catalog")]
    NoCatalog(String),
    #[error("{0} names no schema; qualify it as schema.table or set schema")]
    NoSchema(String),
    #[error("{0} is not a table name")]
    BadName(String),
    #[error("the parameter {0} has no value")]
    MissingParameter(String),
    #[error("the parameter type {0:?} is not a SQL type")]
    BadParameterType(String),
}

/// One named parameter of executeStatement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// None is SQL NULL.
    pub value: Option<String>,
    /// A SQL type the value is cast to.
    pub sql_type: Option<String>,
}

/// The catalog and schema bare names resolve in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub catalog: Option<String>,
    pub schema: Option<String>,
}

/// A checked, rewritten statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedStatement {
    /// What the engine runs: table names point at catalog attachments.
    pub sql: String,
    /// The statement kind recorded in query history (never the text).
    pub kind: &'static str,
    /// Tables read, `catalog.schema.table`.
    pub tables: BTreeSet<String>,
    /// Catalogs to attach.
    pub catalogs: BTreeSet<String>,
}

/// The engine alias of a catalog.
pub fn alias(catalog: &str) -> String {
    format!("{ALIAS_PREFIX}{catalog}")
}

/// The statement kind of a parsed statement, for messages and history.
fn kind_of(statement: &Statement) -> String {
    let text = statement.to_string();
    let word: String = text
        .split_whitespace()
        .next()
        .unwrap_or("statement")
        .to_ascii_uppercase();
    word.chars().filter(char::is_ascii_alphabetic).collect()
}

/// Check one statement and rewrite it for the engine.
pub fn check(
    sql: &str,
    defaults: &Defaults,
    parameters: &[Parameter],
) -> Result<CheckedStatement, StatementError> {
    let mut statements = Parser::parse_sql(&DuckDbDialect {}, sql)
        .map_err(|e| StatementError::Parse(e.to_string()))?;
    if statements.len() != 1 {
        return Err(StatementError::NotOneStatement);
    }
    let mut statement = statements.remove(0);
    if !matches!(statement, Statement::Query(_)) {
        return Err(StatementError::NotReadOnly(kind_of(&statement)));
    }
    let params: BTreeMap<&str, &Parameter> =
        parameters.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut rewrite = Rewrite {
        defaults,
        params,
        skip_relation: false,
        ctes: BTreeSet::new(),
        tables: BTreeSet::new(),
        catalogs: BTreeSet::new(),
    };
    if let ControlFlow::Break(e) = statement.visit(&mut rewrite) {
        return Err(e);
    }
    Ok(CheckedStatement {
        sql: statement.to_string(),
        kind: "SELECT",
        tables: rewrite.tables,
        catalogs: rewrite.catalogs,
    })
}

struct Rewrite<'a> {
    defaults: &'a Defaults,
    params: BTreeMap<&'a str, &'a Parameter>,
    /// The next relation is vector_search's name, not a table.
    skip_relation: bool,
    ctes: BTreeSet<String>,
    tables: BTreeSet<String>,
    catalogs: BTreeSet<String>,
}

/// An identifier as the catalog spells it: unquoted names fold to lower case.
fn spelled(ident: &Ident) -> String {
    match ident.quote_style {
        Some(_) => ident.value.clone(),
        None => ident.value.to_ascii_lowercase(),
    }
}

fn quoted(value: &str) -> ObjectNamePart {
    ObjectNamePart::Identifier(Ident::with_quote('"', value))
}

impl Rewrite<'_> {
    /// `catalog.schema.table` of a relation, defaults applied.
    fn resolve(&self, parts: &[String], shown: &str) -> Result<[String; 3], StatementError> {
        let catalog = || {
            self.defaults
                .catalog
                .clone()
                .ok_or_else(|| StatementError::NoCatalog(shown.to_string()))
        };
        let schema = || {
            self.defaults
                .schema
                .clone()
                .ok_or_else(|| StatementError::NoSchema(shown.to_string()))
        };
        match parts {
            [t] => Ok([catalog()?, schema()?, t.clone()]),
            [s, t] => Ok([catalog()?, s.clone(), t.clone()]),
            [c, s, t] => Ok([c.clone(), s.clone(), t.clone()]),
            _ => Err(StatementError::BadName(shown.to_string())),
        }
    }

    fn parameter(&self, placeholder: &str) -> Result<Expr, StatementError> {
        let name = placeholder.trim_start_matches([':', '$', '?']);
        let p = self
            .params
            .get(name)
            .ok_or_else(|| StatementError::MissingParameter(placeholder.to_string()))?;
        let literal = match &p.value {
            Some(v) => Value::SingleQuotedString(v.clone()),
            None => Value::Null,
        };
        let expr = Expr::Value(literal.with_empty_span());
        let Some(sql_type) = p.sql_type.as_deref().filter(|t| !t.trim().is_empty()) else {
            return Ok(expr);
        };
        let bad = || StatementError::BadParameterType(sql_type.to_string());
        if !sql_type
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " _(),".contains(c))
        {
            return Err(bad());
        }
        let data_type = Parser::new(&DuckDbDialect {})
            .try_with_sql(sql_type)
            .and_then(|mut p| p.parse_data_type())
            .map_err(|_| bad())?;
        Ok(Expr::Cast {
            kind: CastKind::Cast,
            expr: Box::new(expr),
            data_type,
            format: None,
        })
    }
}

/// `vector_search`, unqualified (lake_worker::ai_sql answers it).
fn is_vector_search(name: &ObjectName) -> bool {
    matches!(name.0.as_slice(), [part] if part.as_ident().is_some_and(|i| i.value.eq_ignore_ascii_case(lake_worker::ai_sql::rewrite::VECTOR_SEARCH)))
}

impl VisitorMut for Rewrite<'_> {
    type Break = StatementError;

    fn pre_visit_query(&mut self, query: &mut Query) -> ControlFlow<StatementError> {
        for cte in query.with.iter().flat_map(|w| &w.cte_tables) {
            self.ctes.insert(spelled(&cte.alias.name));
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &mut TableFactor) -> ControlFlow<StatementError> {
        match factor {
            TableFactor::Table {
                name,
                args: Some(_),
                ..
            } if is_vector_search(name) => {
                self.skip_relation = true;
                ControlFlow::Continue(())
            }
            TableFactor::Table { args: None, .. }
            | TableFactor::Derived { .. }
            | TableFactor::NestedJoin { .. } => ControlFlow::Continue(()),
            _ => ControlFlow::Break(StatementError::TableFunction),
        }
    }

    fn pre_visit_relation(&mut self, relation: &mut ObjectName) -> ControlFlow<StatementError> {
        if std::mem::take(&mut self.skip_relation) {
            return ControlFlow::Continue(());
        }
        let shown = relation.to_string();
        let mut parts = Vec::with_capacity(relation.0.len());
        for part in &relation.0 {
            match part.as_ident() {
                Some(ident) => parts.push(spelled(ident)),
                None => return ControlFlow::Break(StatementError::TableFunction),
            }
        }
        if let [name] = parts.as_slice()
            && self.ctes.contains(name)
        {
            return ControlFlow::Continue(());
        }
        let [catalog, schema, table] = match self.resolve(&parts, &shown) {
            Ok(full) => full,
            Err(e) => return ControlFlow::Break(e),
        };
        self.tables.insert(format!("{catalog}.{schema}.{table}"));
        relation.0 = vec![quoted(&alias(&catalog)), quoted(&schema), quoted(&table)];
        self.catalogs.insert(catalog);
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<StatementError> {
        let Expr::Value(v) = expr else {
            return ControlFlow::Continue(());
        };
        let Value::Placeholder(name) = &v.value else {
            return ControlFlow::Continue(());
        };
        match self.parameter(&name.clone()) {
            Ok(replacement) => {
                *expr = replacement;
                ControlFlow::Continue(())
            }
            Err(e) => ControlFlow::Break(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Defaults {
        Defaults {
            catalog: Some("main".into()),
            schema: Some("sales".into()),
        }
    }

    fn ok(sql: &str) -> CheckedStatement {
        check(sql, &defaults(), &[]).unwrap()
    }

    fn tables(sql: &str) -> Vec<String> {
        ok(sql).tables.into_iter().collect()
    }

    #[test]
    fn resolves_and_rewrites_every_table() {
        let c = ok("SELECT o.id FROM orders o JOIN crm.customers c ON o.cid = c.id");
        assert_eq!(
            c.tables.iter().cloned().collect::<Vec<_>>(),
            vec!["main.crm.customers", "main.sales.orders"]
        );
        assert!(
            c.sql.contains("\"lake_main\".\"sales\".\"orders\""),
            "{}",
            c.sql
        );
        assert_eq!(c.catalogs.iter().cloned().collect::<Vec<_>>(), vec!["main"]);
        assert_eq!(
            tables("SELECT * FROM system.access.audit WHERE x IN (SELECT x FROM other.s.t)"),
            vec!["other.s.t", "system.access.audit"]
        );
        assert_eq!(tables("SELECT 1"), Vec::<String>::new());
        assert_eq!(
            tables("SELECT * FROM Sales.Orders"),
            vec!["main.sales.orders"]
        );
    }

    #[test]
    fn leaves_cte_names_alone() {
        let c = ok("WITH t AS (SELECT * FROM orders) SELECT count(*) FROM t");
        assert_eq!(c.tables.len(), 1);
        assert!(c.sql.contains("FROM t"), "{}", c.sql);
    }

    #[test]
    fn refuses_writes_and_state_changes() {
        let writes = [
            ("INSERT INTO orders VALUES (1)", "INSERT"),
            ("DELETE FROM orders", "DELETE"),
            ("UPDATE orders SET x = 1", "UPDATE"),
            ("CREATE TABLE x AS SELECT 1", "CREATE"),
            ("DROP TABLE orders", "DROP"),
            ("COPY orders TO 'x.csv'", "COPY"),
            ("SET threads = 1", "SET"),
            ("ATTACH 'x.db' AS y", "ATTACH"),
        ];
        for (sql, kind) in writes {
            match check(sql, &defaults(), &[]) {
                Err(StatementError::NotReadOnly(k)) => assert_eq!(k, kind, "{sql}"),
                Err(StatementError::Parse(_)) => {}
                other => panic!("{sql}: {other:?}"),
            }
        }
        assert_eq!(
            check("SELECT 1; SELECT 2", &defaults(), &[]),
            Err(StatementError::NotOneStatement)
        );
    }

    #[test]
    fn refuses_table_functions_and_unqualified_names_without_defaults() {
        for sql in [
            "SELECT * FROM read_parquet('s3://lake/x.parquet')",
            "SELECT * FROM range(10)",
        ] {
            assert_eq!(
                check(sql, &defaults(), &[]),
                Err(StatementError::TableFunction),
                "{sql}"
            );
        }
        assert!(matches!(
            check("SELECT * FROM orders", &Defaults::default(), &[]),
            Err(StatementError::NoCatalog(_))
        ));
        let catalog_only = Defaults {
            catalog: Some("main".into()),
            schema: None,
        };
        assert!(matches!(
            check("SELECT * FROM orders", &catalog_only, &[]),
            Err(StatementError::NoSchema(_))
        ));
        assert!(matches!(
            check("SELECT * FROM a.b.c.d", &defaults(), &[]),
            Err(StatementError::BadName(_))
        ));
    }

    // covers("AC-AI14-04")
    #[test]
    fn accepts_vector_search_as_the_only_table_function() {
        let c = ok(
            "SELECT v.id, o.total FROM vector_search(index => 'main.docs.idx', query_text => 'refunds', num_results => 3) AS v JOIN orders o ON o.id = v.id",
        );
        assert!(
            c.sql.contains("vector_search(index => 'main.docs.idx'"),
            "{}",
            c.sql
        );
        assert_eq!(
            tables("SELECT * FROM vector_search(index => 'i', query_text => 'x')"),
            Vec::<String>::new()
        );
        assert_eq!(
            check("SELECT * FROM main.s.vector_search('x')", &defaults(), &[]),
            Err(StatementError::TableFunction)
        );
    }

    #[test]
    fn binds_named_parameters_as_literals() {
        let params = [
            Parameter {
                name: "region".into(),
                value: Some("EU'; DROP".into()),
                sql_type: None,
            },
            Parameter {
                name: "n".into(),
                value: Some("5".into()),
                sql_type: Some("INT".into()),
            },
            Parameter {
                name: "gone".into(),
                value: None,
                sql_type: None,
            },
        ];
        let c = check(
            "SELECT * FROM orders WHERE region = :region AND n > $n OR x = :gone",
            &defaults(),
            &params,
        )
        .unwrap();
        assert!(c.sql.contains("'EU''; DROP'"), "{}", c.sql);
        assert!(c.sql.contains("CAST('5' AS INT)"), "{}", c.sql);
        assert!(c.sql.contains("NULL"), "{}", c.sql);
        assert_eq!(
            check("SELECT :missing", &defaults(), &[]),
            Err(StatementError::MissingParameter(":missing".into()))
        );
        let bad = [Parameter {
            name: "n".into(),
            value: Some("1".into()),
            sql_type: Some("INT); DROP TABLE x; --".into()),
        }];
        assert!(matches!(
            check("SELECT :n", &defaults(), &bad),
            Err(StatementError::BadParameterType(_))
        ));
    }
}
