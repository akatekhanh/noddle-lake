//! The shapes a serving query may take beyond its table references, so the
//! gateway sees every table a query can read (R-04, P-AUTHZ-01): ClickHouse
//! also reads tables through `x IN (<name>)`, the `in` function family and
//! functions that take a table or dictionary name. Clauses are an allowlist
//! (plain SELECT, set operations, subqueries); functions are a denylist of
//! the families that read by name, change or reveal server state, or stall
//! the engine, because ClickHouse has close to two thousand functions plus
//! combinators and an allowlist would refuse ordinary dashboard SQL.

use super::sql::SqlError;
use sqlparser::ast::{Expr, ObjectName, Query, Select, SetExpr};

/// Lower-cased names of functions a serving query may not call.
const DENIED_FUNCTIONS: &[&str] = &[
    // read a table or its definition by name
    "joinget",
    "joingetornull",
    "hascolumnintable",
    "getmaxtablenamelengthfordatabase",
    // read settings, server configuration or files
    "getsetting",
    "getsettingordefault",
    "getserversetting",
    "getmergetreesetting",
    "getmacro",
    "globalvariable",
    "getclienthttpheader",
    "file",
    "filesystemavailable",
    "filesystemcapacity",
    "filesystemunreserved",
    // reveal the host or its access configuration
    "hostname",
    "fullhostname",
    "fqdn",
    "serveruuid",
    "getoskernelversion",
    "getserverport",
    "tcpport",
    "uptime",
    "zookeepersessionuptime",
    "buildid",
    "displayname",
    "currentprofiles",
    "enabledprofiles",
    "defaultprofiles",
    "currentroles",
    "enabledroles",
    "defaultroles",
    "addresstoline",
    "addresstolinewithinlines",
    "addresstosymbol",
    "demangle",
    "logtrace",
    "hasthreadfuzzer",
    // side effects, models, stalls
    "generateserialid",
    "catboostevaluate",
    "sleep",
    "sleepeachrow",
];

/// Refuses clauses outside a plain SELECT (SETTINGS, FORMAT, INTO, FOR,
/// locks, pipes, VALUES, DML bodies).
pub fn check_query(query: &Query) -> Result<(), SqlError> {
    if query.settings.is_some() {
        return Err(SqlError::Clause("SETTINGS"));
    }
    if query.format_clause.is_some() {
        return Err(SqlError::Clause("FORMAT"));
    }
    if query.for_clause.is_some() {
        return Err(SqlError::Clause("FOR"));
    }
    if !query.locks.is_empty() {
        return Err(SqlError::Clause("a locking clause"));
    }
    if !query.pipe_operators.is_empty() {
        return Err(SqlError::Clause("a pipe operator"));
    }
    check_body(&query.body)
}

fn check_body(body: &SetExpr) -> Result<(), SqlError> {
    match body {
        SetExpr::Select(select) => check_select(select),
        // Visited as a query of its own.
        SetExpr::Query(_) => Ok(()),
        SetExpr::SetOperation { left, right, .. } => {
            check_body(left)?;
            check_body(right)
        }
        SetExpr::Values(_) => Err(SqlError::Clause("VALUES")),
        SetExpr::Table(_) => Err(SqlError::Clause("TABLE")),
        _ => Err(SqlError::NotSelect),
    }
}

fn check_select(select: &Select) -> Result<(), SqlError> {
    if select.into.is_some() {
        return Err(SqlError::Clause("INTO"));
    }
    if !select.lateral_views.is_empty() {
        return Err(SqlError::Clause("LATERAL VIEW"));
    }
    if select.connect_by.is_some() {
        return Err(SqlError::Clause("CONNECT BY"));
    }
    Ok(())
}

/// Refuses expressions through which ClickHouse reads a table the gateway
/// would not see, and denied functions.
pub fn check_expr(expr: &Expr) -> Result<(), SqlError> {
    match expr {
        Expr::InList { list, .. } => match list.as_slice() {
            [only] if names_a_table(only) => Err(SqlError::TableOperand),
            _ => Ok(()),
        },
        Expr::AnyOp { right, .. } | Expr::AllOp { right, .. } if names_a_table(right) => {
            Err(SqlError::TableOperand)
        }
        Expr::InUnnest { .. } => Err(SqlError::Clause("IN UNNEST")),
        Expr::Function(f) => check_function(&f.name),
        _ => Ok(()),
    }
}

/// A bare or qualified name, in any number of parentheses: ClickHouse reads
/// it as a table on the right of IN.
fn names_a_table(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => true,
        Expr::Nested(inner) => names_a_table(inner),
        _ => false,
    }
}

fn check_function(name: &ObjectName) -> Result<(), SqlError> {
    let [part] = name.0.as_slice() else {
        return Err(SqlError::Function(name.to_string()));
    };
    let Some(ident) = part.as_ident() else {
        return Err(SqlError::Function(name.to_string()));
    };
    if is_denied_function(&ident.value) {
        return Err(SqlError::Function(ident.value.clone()));
    }
    Ok(())
}

/// Whether a serving query may not call `name`: the denied list, every
/// dictionary function, every member of the `in` family (in, notIn, nullIn,
/// notNullIn, their global and IgnoreSet forms), and internal functions
/// (leading underscore).
pub fn is_denied_function(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with('_') || lower.starts_with("dict") {
        return true;
    }
    let base = lower.strip_prefix("global").unwrap_or(&lower);
    let base = base.strip_suffix("ignoreset").unwrap_or(base);
    if matches!(base, "in" | "notin" | "nullin" | "notnullin") {
        return true;
    }
    DENIED_FUNCTIONS.contains(&lower.as_str())
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
