//! vector_search(index => ..., query_text => ..., num_results => ...,
//! query_type => 'ANN' | 'HYBRID', filters => '{...}', columns => [...]):
//! constant arguments, answered by the AI gateway's queryVectorIndex as the
//! caller (SELECT on the index is its check) and inlined as a VALUES
//! relation, so the engine never runs a table function.
//!
//! HYBRID: the gateway ranks by vector similarity only, so a hybrid query
//! asks it for more candidates and fuses that ranking with a keyword ranking
//! of the candidates' text (reciprocal rank fusion); keywords never find a
//! row the vector ranking did not return.

use super::error::AiError;
use super::runtime::AiRuntime;
use super::transport::VectorAnswer;
use serde_json::{Map, Value, json};
use sqlparser::ast::{Expr, FunctionArg, FunctionArgExpr, UnaryOperator, Value as SqlValue};

const FUNCTION: &str = "vector_search";
/// queryVectorIndex's num_results bounds (openapi).
pub const MAX_RESULTS: u32 = 100;
const DEFAULT_RESULTS: u32 = 10;
/// Candidates per requested row for HYBRID.
const HYBRID_FACTOR: u32 = 4;
/// Reciprocal rank fusion constant.
const RRF_K: f64 = 60.0;

/// One vector_search call's arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorCall {
    pub index: String,
    pub query_text: Option<String>,
    pub query_vector: Option<Vec<f64>>,
    pub num_results: u32,
    pub hybrid: bool,
    pub filters: Option<Map<String, Value>>,
    pub columns: Vec<String>,
}

/// A constant argument.
#[derive(Clone, Debug, PartialEq)]
enum Lit {
    Text(String),
    Number(f64),
    List(Vec<Lit>),
}

fn literal(expr: &Expr) -> Option<Lit> {
    match expr {
        Expr::Value(v) => match &v.value {
            SqlValue::SingleQuotedString(s) | SqlValue::DoubleQuotedString(s) => {
                Some(Lit::Text(s.clone()))
            }
            SqlValue::Number(n, _) => n.parse().ok().map(Lit::Number),
            _ => None,
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => match literal(expr)? {
            Lit::Number(n) => Some(Lit::Number(-n)),
            _ => None,
        },
        Expr::Array(a) => a
            .elem
            .iter()
            .map(literal)
            .collect::<Option<_>>()
            .map(Lit::List),
        Expr::Nested(e) => literal(e),
        _ => None,
    }
}

fn invalid(detail: impl Into<String>) -> AiError {
    AiError::invalid(FUNCTION, detail)
}

fn text(name: &str, lit: Lit) -> Result<String, AiError> {
    match lit {
        Lit::Text(s) => Ok(s),
        _ => Err(invalid(format!("{name} must be a string"))),
    }
}

/// Positional arguments: index, query_text, num_results.
const POSITIONAL: [&str; 3] = ["index", "query_text", "num_results"];

/// Read the call's arguments (all constants).
pub fn parse_args(args: &[FunctionArg]) -> Result<VectorCall, AiError> {
    let mut call = VectorCall {
        index: String::new(),
        query_text: None,
        query_vector: None,
        num_results: DEFAULT_RESULTS,
        hybrid: false,
        filters: None,
        columns: vec![],
    };
    for (i, arg) in args.iter().enumerate() {
        let (name, expr) = match arg {
            FunctionArg::Named {
                name,
                arg: FunctionArgExpr::Expr(e),
                ..
            } => (name.value.to_ascii_lowercase(), e),
            FunctionArg::Unnamed(FunctionArgExpr::Expr(e)) => match POSITIONAL.get(i) {
                Some(n) => ((*n).to_string(), e),
                None => {
                    return Err(invalid(
                        "name the arguments after num_results (filters => ...)",
                    ));
                }
            },
            _ => return Err(invalid("arguments must be name => constant")),
        };
        let lit = literal(expr).ok_or_else(|| invalid(format!("{name} must be a constant")))?;
        apply(&mut call, &name, lit)?;
    }
    if call.index.trim().is_empty() {
        return Err(invalid(
            "index is required (index => 'catalog.schema.index')",
        ));
    }
    if call.query_text.is_none() == call.query_vector.is_none() {
        return Err(invalid("give exactly one of query_text and query_vector"));
    }
    if call.hybrid && call.query_text.is_none() {
        return Err(invalid("query_type HYBRID needs query_text"));
    }
    Ok(call)
}

fn apply(call: &mut VectorCall, name: &str, lit: Lit) -> Result<(), AiError> {
    match name {
        "index" | "index_name" => call.index = text(name, lit)?,
        "query_text" | "query" => call.query_text = Some(text(name, lit)?),
        "query_vector" => match lit {
            Lit::List(items) => {
                let v: Option<Vec<f64>> = items
                    .into_iter()
                    .map(|l| match l {
                        Lit::Number(n) => Some(n),
                        _ => None,
                    })
                    .collect();
                call.query_vector =
                    Some(v.ok_or_else(|| invalid("query_vector must be a list of numbers"))?);
            }
            _ => return Err(invalid("query_vector must be a list of numbers")),
        },
        "num_results" => match lit {
            Lit::Number(n) if n.fract() == 0.0 && (1.0..=f64::from(MAX_RESULTS)).contains(&n) => {
                call.num_results = n as u32;
            }
            _ => return Err(invalid(format!("num_results must be 1 to {MAX_RESULTS}"))),
        },
        "query_type" => {
            call.hybrid = match text(name, lit)?.to_ascii_uppercase().as_str() {
                "ANN" => false,
                "HYBRID" => true,
                _ => return Err(invalid("query_type is ANN or HYBRID")),
            };
        }
        "filters" => {
            let raw = text(name, lit)?;
            match serde_json::from_str::<Value>(&raw) {
                Ok(Value::Object(m)) => call.filters = Some(m),
                _ => return Err(invalid("filters must be a JSON object string")),
            }
        }
        "columns" => {
            call.columns = match lit {
                Lit::Text(s) => s
                    .split(',')
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty())
                    .collect(),
                Lit::List(items) => items
                    .into_iter()
                    .map(|l| text("columns", l))
                    .collect::<Result<_, _>>()?,
                Lit::Number(_) => return Err(invalid("columns must be a list of names")),
            };
        }
        other => return Err(invalid(format!("unknown argument {other}"))),
    }
    Ok(())
}

/// queryVectorIndex's body for the call.
fn body(call: &VectorCall) -> Value {
    let n = if call.hybrid {
        (call.num_results * HYBRID_FACTOR).min(MAX_RESULTS)
    } else {
        call.num_results
    };
    let mut b = json!({ "num_results": n });
    if let Some(t) = &call.query_text {
        b["query_text"] = json!(t);
    }
    if let Some(v) = &call.query_vector {
        b["query_vector"] = json!(v);
    }
    if let Some(f) = &call.filters {
        b["filters"] = Value::Object(f.clone());
    }
    if !call.columns.is_empty() {
        b["columns"] = json!(call.columns);
    }
    b
}

/// Run the call as the statement's principal.
pub fn run(call: &VectorCall, rt: &AiRuntime) -> Result<VectorAnswer, AiError> {
    let answer = rt.vector_query(&call.index, &body(call))?;
    Ok(if call.hybrid {
        fuse(
            answer,
            call.query_text.as_deref().unwrap_or_default(),
            call.num_results,
        )
    } else {
        answer
    })
}

/// The index name as one URL path segment.
pub fn path_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn terms(text: &str) -> Vec<String> {
    let mut t: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect();
    t.sort();
    t.dedup();
    t
}

/// Reciprocal rank fusion of the vector ranking and a keyword ranking.
pub fn fuse(mut answer: VectorAnswer, query: &str, n: u32) -> VectorAnswer {
    let score_at = answer.columns.iter().position(|c| c == "score");
    let q = terms(query);
    let hits: Vec<usize> = answer
        .rows
        .iter()
        .map(|row| {
            let text: String = row
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            let words = terms(&text);
            q.iter().filter(|t| words.binary_search(t).is_ok()).count()
        })
        .collect();
    let mut by_keyword: Vec<usize> = (0..answer.rows.len()).filter(|i| hits[*i] > 0).collect();
    by_keyword.sort_by(|a, b| hits[*b].cmp(&hits[*a]).then(a.cmp(b)));
    let mut fused: Vec<(f64, usize)> = (0..answer.rows.len())
        .map(|i| {
            let mut s = 1.0 / (RRF_K + (i + 1) as f64);
            if let Some(k) = by_keyword.iter().position(|x| *x == i) {
                s += 1.0 / (RRF_K + (k + 1) as f64);
            }
            (s, i)
        })
        .collect();
    fused.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    fused.truncate(n as usize);
    let mut rows = std::mem::take(&mut answer.rows);
    answer.rows = fused
        .into_iter()
        .map(|(s, i)| {
            let mut row = std::mem::take(&mut rows[i]);
            if let Some(at) = score_at {
                row[at] = json!(s);
            }
            row
        })
        .collect();
    answer
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ColType {
    Unknown,
    BigInt,
    Double,
    Boolean,
    Text,
}

impl ColType {
    fn sql(self) -> &'static str {
        match self {
            ColType::BigInt => "BIGINT",
            ColType::Double => "DOUBLE",
            ColType::Boolean => "BOOLEAN",
            ColType::Unknown | ColType::Text => "VARCHAR",
        }
    }

    fn merge(self, v: &Value) -> ColType {
        let this = match v {
            Value::Null => return self,
            Value::Bool(_) => ColType::Boolean,
            Value::Number(n) if n.is_i64() => ColType::BigInt,
            Value::Number(_) => ColType::Double,
            _ => ColType::Text,
        };
        match (self, this) {
            (ColType::Unknown, t) => t,
            (a, b) if a == b => a,
            (ColType::BigInt, ColType::Double) | (ColType::Double, ColType::BigInt) => {
                ColType::Double
            }
            _ => ColType::Text,
        }
    }
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn sql_literal(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(b) => {
            if *b {
                "TRUE".into()
            } else {
                "FALSE".into()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}

/// The answer as a query: typed columns over a VALUES list.
pub fn relation_sql(answer: &VectorAnswer) -> String {
    let mut columns = answer.columns.clone();
    if !columns.iter().any(|c| c == "score") {
        columns.push("score".into());
    }
    let types: Vec<ColType> = columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if c == "score" {
                return ColType::Double;
            }
            answer.rows.iter().fold(ColType::Unknown, |t, r| {
                t.merge(r.get(i).unwrap_or(&Value::Null))
            })
        })
        .collect();
    if answer.rows.is_empty() {
        let cols: Vec<String> = columns
            .iter()
            .zip(&types)
            .map(|(c, t)| format!("CAST(NULL AS {}) AS {}", t.sql(), quote_ident(c)))
            .collect();
        return format!("SELECT {} WHERE false", cols.join(", "));
    }
    let select: Vec<String> = columns
        .iter()
        .zip(&types)
        .enumerate()
        .map(|(i, (c, t))| format!("CAST(c{i} AS {}) AS {}", t.sql(), quote_ident(c)))
        .collect();
    let rows: Vec<String> = answer
        .rows
        .iter()
        .map(|r| {
            let vals: Vec<String> = (0..columns.len())
                .map(|i| match (r.get(i), types[i]) {
                    (Some(v @ (Value::Array(_) | Value::Object(_))), _) => {
                        sql_literal(&Value::String(v.to_string()))
                    }
                    (Some(v), ColType::Text) if !v.is_string() && !v.is_null() => {
                        sql_literal(&Value::String(v.to_string()))
                    }
                    (Some(v), _) => sql_literal(v),
                    (None, _) => "NULL".into(),
                })
                .collect();
            format!("({})", vals.join(", "))
        })
        .collect();
    let names: Vec<String> = (0..columns.len()).map(|i| format!("c{i}")).collect();
    format!(
        "SELECT {} FROM (VALUES {}) AS v({})",
        select.join(", "),
        rows.join(", "),
        names.join(", ")
    )
}

#[cfg(test)]
#[path = "vector_tests.rs"]
mod tests;
