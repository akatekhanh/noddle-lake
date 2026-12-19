//! What runs before the engine sees a statement that uses AI functions:
//! - `ai_query(e, p, '<options>')` with a constant fail_on_error false
//!   becomes `ai_query_with_errors(...)` (a STRUCT-returning function: the
//!   return type cannot follow an argument's value);
//! - each `vector_search(...)` relation is answered by the AI gateway as
//!   the caller and replaced by a VALUES relation (`vector`).
//!
//! A statement that needs neither is returned as written, so job SQL that
//! the parser does not know keeps running unchanged.

use super::error::AiError;
use super::functions::ERRORS_VARIANT;
use super::options::returns_errors;
use super::runtime::AiRuntime;
use super::vector;
use sqlparser::ast::{
    Expr, FunctionArg, FunctionArgExpr, FunctionArguments, Ident, ObjectName, ObjectNamePart,
    SetExpr, Statement, TableAlias, TableFactor, Value, VisitMut, VisitorMut,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;
use std::ops::ControlFlow;

pub const VECTOR_SEARCH: &str = "vector_search";

/// The statement may call an AI function (a cheap text test).
pub fn mentions_ai(sql: &str) -> bool {
    let s = sql.to_ascii_lowercase();
    s.contains("ai_") || s.contains(VECTOR_SEARCH)
}

/// The statement may call a task function (whose endpoint is a default).
pub fn mentions_task_function(sql: &str) -> bool {
    let s = sql.to_ascii_lowercase();
    super::spec::Task::ALL
        .iter()
        .any(|t| s.contains(t.function()))
}

fn needs_rewrite(sql: &str) -> bool {
    let s = sql.to_ascii_lowercase();
    s.contains(VECTOR_SEARCH)
        || (s.contains("ai_query") && (s.contains("fail_on_error") || s.contains("failonerror")))
}

/// The last part of a function or relation name, lower-cased.
fn base_name(name: &ObjectName) -> Option<String> {
    match name.0.as_slice() {
        [ObjectNamePart::Identifier(i)] => Some(i.value.to_ascii_lowercase()),
        _ => None,
    }
}

/// The statement the engine runs.
pub fn prepare(sql: &str, rt: &AiRuntime) -> Result<String, AiError> {
    if !needs_rewrite(sql) {
        return Ok(sql.to_string());
    }
    let mut statements = match Parser::parse_sql(&DuckDbDialect {}, sql) {
        Ok(s) => s,
        Err(e) if sql.to_ascii_lowercase().contains(VECTOR_SEARCH) => {
            return Err(AiError::invalid(
                VECTOR_SEARCH,
                format!("the statement could not be read to answer vector_search: {e}"),
            ));
        }
        // ai_query then reports a non-constant fail_on_error itself.
        Err(_) => return Ok(sql.to_string()),
    };
    let mut rewrite = Rewrite { rt, changed: false };
    for s in &mut statements {
        if let ControlFlow::Break(e) = s.visit(&mut rewrite) {
            return Err(e);
        }
    }
    if !rewrite.changed {
        return Ok(sql.to_string());
    }
    Ok(statements
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(";\n"))
}

struct Rewrite<'a> {
    rt: &'a AiRuntime,
    changed: bool,
}

fn constant_text(arg: &FunctionArg) -> Option<&str> {
    let (FunctionArg::Unnamed(FunctionArgExpr::Expr(Expr::Value(v)))
    | FunctionArg::Named {
        arg: FunctionArgExpr::Expr(Expr::Value(v)),
        ..
    }) = arg
    else {
        return None;
    };
    match &v.value {
        Value::SingleQuotedString(s) => Some(s),
        _ => None,
    }
}

impl VisitorMut for Rewrite<'_> {
    type Break = AiError;

    fn pre_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<AiError> {
        let Expr::Function(f) = expr else {
            return ControlFlow::Continue(());
        };
        if base_name(&f.name).as_deref() != Some("ai_query") {
            return ControlFlow::Continue(());
        }
        let FunctionArguments::List(list) = &f.args else {
            return ControlFlow::Continue(());
        };
        if list
            .args
            .get(2)
            .and_then(constant_text)
            .is_some_and(returns_errors)
        {
            f.name = ObjectName(vec![ObjectNamePart::Identifier(Ident::new(ERRORS_VARIANT))]);
            self.changed = true;
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &mut TableFactor) -> ControlFlow<AiError> {
        let TableFactor::Table {
            name,
            args: Some(args),
            alias,
            ..
        } = factor
        else {
            return ControlFlow::Continue(());
        };
        if base_name(name).as_deref() != Some(VECTOR_SEARCH) {
            return ControlFlow::Continue(());
        }
        let relation = vector::parse_args(&args.args)
            .and_then(|call| vector::run(&call, self.rt))
            .map(|answer| vector::relation_sql(&answer));
        let sql = match relation {
            Ok(sql) => sql,
            Err(e) => return ControlFlow::Break(e),
        };
        let subquery = match Parser::parse_sql(&DuckDbDialect {}, &sql)
            .ok()
            .and_then(|mut s| s.pop())
        {
            Some(Statement::Query(q)) if matches!(*q.body, SetExpr::Select(_)) => q,
            _ => {
                return ControlFlow::Break(AiError::invalid(
                    VECTOR_SEARCH,
                    "the index answered rows that cannot be read",
                ));
            }
        };
        let alias = alias.take().or_else(|| {
            Some(TableAlias {
                name: Ident::new(VECTOR_SEARCH),
                columns: vec![],
            })
        });
        *factor = TableFactor::Derived {
            lateral: false,
            subquery,
            alias,
        };
        self.changed = true;
        ControlFlow::Continue(())
    }
}
