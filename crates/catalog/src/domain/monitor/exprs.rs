//! Slicing expressions and custom metrics: single SQL expressions over the
//! monitored table's own columns, checked with sqlparser (the DuckDB
//! dialect the worker runs) and re-rendered from their parse, so no
//! comment, second statement or unbalanced quote of the input reaches a
//! job's SQL. A refresh runs as the monitor's owner while any MANAGE holder
//! may edit the definition, so expressions may not reach past the table:
//! no subquery, no qualified name (another table's column or a catalog
//! function), no table function, file reader or AI function.

use std::ops::ControlFlow;

use sqlparser::ast::{Expr, ObjectName, visit_expressions};

use super::Problem;
use super::columns::{TableColumn, find};
use crate::domain::metric_view::{AGGREGATES, parse_expr};

/// What an expression is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// A row-level value each distinct result of which is a slice.
    Slice,
    /// An aggregate over a window's rows.
    Metric,
}

/// Function name prefixes and names that read outside the table or call out.
const FORBIDDEN_PREFIXES: [&str; 2] = ["ai_", "read_"];
const FORBIDDEN: [&str; 13] = [
    "vector_search",
    "getenv",
    "query",
    "query_table",
    "glob",
    "iceberg_scan",
    "iceberg_metadata",
    "parquet_scan",
    "delta_scan",
    "sniff_csv",
    "http_get",
    "http_post",
    "load_extension",
];

#[derive(Default)]
struct Scan {
    aggregate: bool,
    problems: Vec<String>,
}

fn last_part(name: &ObjectName) -> String {
    name.0
        .last()
        .and_then(|p| p.as_ident())
        .map(|i| i.value.to_ascii_lowercase())
        .unwrap_or_default()
}

fn forbidden(name: &str) -> bool {
    FORBIDDEN_PREFIXES.iter().any(|p| name.starts_with(p)) || FORBIDDEN.contains(&name)
}

fn scan_function(f: &sqlparser::ast::Function, s: &mut Scan) {
    let name = last_part(&f.name);
    if f.name.0.len() > 1 {
        s.problems
            .push(format!("{}: qualified functions are not allowed", f.name));
    } else if forbidden(&name) {
        s.problems.push(format!("{name}() is not allowed here"));
    }
    if f.over.is_some() {
        s.problems
            .push("window functions (OVER) are not supported".into());
    } else if AGGREGATES.contains(&name.as_str()) {
        s.aggregate = true;
    }
}

fn scan(expr: &Expr, columns: &[TableColumn]) -> Scan {
    let mut s = Scan::default();
    let _ = visit_expressions(expr, |e| {
        match e {
            Expr::Function(f) => scan_function(f, &mut s),
            Expr::Subquery(_) | Expr::InSubquery { .. } | Expr::Exists { .. } => {
                s.problems.push("subqueries are not allowed".into());
            }
            Expr::Identifier(i) if find(columns, &i.value).is_none() => {
                s.problems
                    .push(format!("{} is not a column of the table", i.value));
            }
            Expr::CompoundIdentifier(parts) => {
                let joined: Vec<&str> = parts.iter().map(|p| p.value.as_str()).collect();
                s.problems.push(format!(
                    "{}: name columns of the table without a qualifier",
                    joined.join(".")
                ));
            }
            _ => {}
        }
        ControlFlow::<()>::Continue(())
    });
    s
}

/// The expression re-rendered from its parse, or None with its problems
/// added at `path`.
pub(crate) fn checked(
    sql: &str,
    path: &str,
    role: Role,
    columns: &[TableColumn],
    problems: &mut Vec<Problem>,
) -> Option<String> {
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
    let s = scan(&expr, columns);
    let before = problems.len();
    problems.extend(s.problems.into_iter().map(|m| Problem::at(path, m)));
    match (role, s.aggregate) {
        (Role::Slice, true) => problems.push(Problem::at(
            path,
            "a slicing expression is row-level; it may not aggregate",
        )),
        (Role::Metric, false) => problems.push(Problem::at(
            path,
            "a custom metric aggregates (SUM, COUNT, AVG, MIN, MAX, ...)",
        )),
        _ => {}
    }
    (problems.len() == before).then(|| expr.to_string())
}
