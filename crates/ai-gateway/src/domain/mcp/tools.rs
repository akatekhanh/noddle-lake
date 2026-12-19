//! The MCP servers' scopes and their tools (phase 16), built from catalog
//! metadata the caller may see. Pure: no tool is listed or run here; the
//! application decides who may run what.
//!
//! - functions/{catalog}/{schema}: each SQL function the caller may
//!   EXECUTE, named as the function, its comment as the description and a
//!   JSON schema from its typed parameters;
//! - vector-search/{catalog}/{schema}: each vector index the caller may
//!   SELECT, a similarity search named as the index;
//! - sql: `execute_sql`, one read-only statement on a SQL warehouse the
//!   caller may use;
//! - qa-spaces/{id}: `ask`, a question to a Q&A space the caller may run.

use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Most tools one server lists.
pub const MAX_TOOLS: usize = 100;

/// Which server a URL names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Functions { catalog: String, schema: String },
    VectorSearch { catalog: String, schema: String },
    Sql,
    QaSpace { id: Uuid },
}

impl Scope {
    /// The scope as recorded with each call (`functions/main.sales`).
    pub fn label(&self) -> String {
        match self {
            Scope::Functions { catalog, schema } => format!("functions/{catalog}.{schema}"),
            Scope::VectorSearch { catalog, schema } => {
                format!("vector-search/{catalog}.{schema}")
            }
            Scope::Sql => "sql".into(),
            Scope::QaSpace { id } => format!("qa-spaces/{id}"),
        }
    }

    /// Guidance for the model that uses this server.
    pub fn instructions(&self) -> String {
        match self {
            Scope::Functions { catalog, schema } => format!(
                "SQL functions of schema {catalog}.{schema} you may EXECUTE. Each call runs on a SQL warehouse as you; tables a function reads need SELECT."
            ),
            Scope::VectorSearch { catalog, schema } => format!(
                "Similarity search over the vector indexes of schema {catalog}.{schema} you may SELECT."
            ),
            Scope::Sql => "Read-only SQL on a SQL warehouse you may use: one SELECT per call, as you; results are capped.".into(),
            Scope::QaSpace { .. } => "Ask a Q&A space a question about its curated data. The answer is SQL with an explanation; run it with the SQL server's execute_sql on the warehouse the answer names.".into(),
        }
    }
}

/// One MCP tool definition.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: Value,
    pub read_only: bool,
}

impl Tool {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": { "readOnlyHint": self.read_only, "openWorldHint": false },
        });
        if let Some(t) = &self.title {
            v["title"] = json!(t);
        }
        v
    }
}

/// A tool name as the specification recommends (letters, digits, `_`, `-`,
/// `.`, at most 128 characters).
pub fn tool_name(raw: &str) -> String {
    let mut name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    name.truncate(128);
    name
}

/// The JSON schema of a SQL type (catalog `type_text`).
pub fn json_type(type_text: &str) -> Value {
    let t = type_text.trim().to_ascii_uppercase();
    let base = t.split(['(', '<', ' ']).next().unwrap_or_default();
    match base {
        "TINYINT" | "BYTE" | "SMALLINT" | "SHORT" | "INT" | "INTEGER" | "BIGINT" | "LONG"
        | "HUGEINT" => json!({ "type": "integer" }),
        "FLOAT" | "REAL" | "DOUBLE" | "DECIMAL" | "NUMERIC" | "DEC" => json!({ "type": "number" }),
        "BOOLEAN" | "BOOL" => json!({ "type": "boolean" }),
        "DATE" => json!({ "type": "string", "format": "date" }),
        "TIMESTAMP" | "TIMESTAMP_NTZ" | "TIMESTAMPTZ" => {
            json!({ "type": "string", "format": "date-time" })
        }
        "ARRAY" | "LIST" => json!({ "type": "array" }),
        "MAP" | "STRUCT" => json!({ "type": "object" }),
        _ => json!({ "type": "string" }),
    }
}

/// One typed parameter of a catalog function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub type_text: String,
}

/// A catalog SQL function, as getFunction / listFunctions answer it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionDef {
    pub name: String,
    pub full_name: String,
    pub comment: Option<String>,
    pub params: Vec<Param>,
    pub data_type: String,
    pub sql_body: bool,
    pub definition: String,
    /// The catalog's browse_only: false when the caller holds EXECUTE,
    /// MANAGE or ownership (UcObjectBase).
    pub browse_only: Option<bool>,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

impl FunctionDef {
    pub fn from_catalog(v: &Value) -> Option<Self> {
        let params = v
            .get("input_params")
            .and_then(Value::as_array)
            .map(|ps| {
                ps.iter()
                    .filter_map(|p| {
                        Some(Param {
                            name: text(p, "name")?,
                            type_text: text(p, "type_text").unwrap_or_else(|| "STRING".into()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            name: text(v, "name")?,
            full_name: text(v, "full_name")?,
            comment: text(v, "comment"),
            params,
            data_type: text(v, "data_type").unwrap_or_else(|| "STRING".into()),
            sql_body: text(v, "routine_body").is_none_or(|b| b.eq_ignore_ascii_case("SQL")),
            definition: text(v, "routine_definition")?,
            browse_only: v.get("browse_only").and_then(Value::as_bool),
        })
    }

    /// Whether the caller may run it here: a SQL body and the catalog's
    /// word that it holds more than metadata.
    pub fn executable(&self) -> bool {
        self.sql_body && self.browse_only == Some(false)
    }

    pub fn tool(&self) -> Tool {
        let mut props = Map::new();
        for p in &self.params {
            let mut schema = json_type(&p.type_text);
            schema["description"] = json!(format!("{} ({})", p.name, p.type_text));
            props.insert(p.name.clone(), schema);
        }
        let required: Vec<&str> = self.params.iter().map(|p| p.name.as_str()).collect();
        let description = match &self.comment {
            Some(c) => format!(
                "{c} (SQL function {}, returns {})",
                self.full_name, self.data_type
            ),
            None => format!(
                "SQL function {} returning {}.",
                self.full_name, self.data_type
            ),
        };
        Tool {
            name: tool_name(&self.name),
            title: Some(self.full_name.clone()),
            description,
            input_schema: json!({
                "type": "object",
                "properties": props,
                "required": required,
                "additionalProperties": false,
            }),
            read_only: true,
        }
    }
}

/// A named statement parameter (executeStatement `parameters`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatementParam {
    pub name: String,
    pub value: Option<String>,
    pub type_text: String,
}

/// An argument as statement parameter text: strings as they are, numbers
/// and booleans printed, null as NULL, arrays and objects as JSON.
pub fn argument_text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

fn quoted(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// The statement that calls `f` with `args`: its SQL body over a one-row
/// relation that binds each parameter by name, values sent as typed
/// statement parameters (never spliced into the text). Unknown and missing
/// arguments are refused.
pub fn call_statement(
    f: &FunctionDef,
    args: &Map<String, Value>,
) -> Result<(String, Vec<StatementParam>), String> {
    if let Some(unknown) = args
        .keys()
        .find(|k| !f.params.iter().any(|p| &p.name == *k))
    {
        return Err(format!("{} has no parameter {unknown}", f.full_name));
    }
    let mut binds = Vec::new();
    let mut params = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        let value = args
            .get(&p.name)
            .ok_or_else(|| format!("missing argument {}", p.name))?;
        let bound = format!("mcp_arg_{i}");
        binds.push(format!(":{bound} AS {}", quoted(&p.name)));
        params.push(StatementParam {
            name: bound,
            value: argument_text(value),
            type_text: p.type_text.clone(),
        });
    }
    let body = f.definition.trim().trim_end_matches(';');
    let sql = if binds.is_empty() {
        format!("SELECT ({body}) AS \"result\"")
    } else {
        format!(
            "SELECT ({body}) AS \"result\" FROM (SELECT {}) AS mcp_args",
            binds.join(", ")
        )
    };
    Ok((sql, params))
}

/// A vector index as listVectorIndexes answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexDef {
    pub full_name: String,
    pub source_table: String,
    pub primary_key: Option<String>,
    pub status: Option<String>,
}

impl IndexDef {
    pub fn from_catalog(v: &Value) -> Option<Self> {
        Some(Self {
            full_name: text(v, "name")?,
            source_table: text(v, "source_table").unwrap_or_default(),
            primary_key: text(v, "primary_key"),
            status: text(v, "status"),
        })
    }

    /// The index's own name when it lives in `catalog.schema`.
    pub fn short_in(&self, catalog: &str, schema: &str) -> Option<&str> {
        self.full_name
            .strip_prefix(catalog)?
            .strip_prefix('.')?
            .strip_prefix(schema)?
            .strip_prefix('.')
            .filter(|n| !n.is_empty() && !n.contains('.'))
    }

    pub fn tool(&self, short: &str, max_results: u32) -> Tool {
        let key = self
            .primary_key
            .as_deref()
            .map(|k| format!(", key {k}"))
            .unwrap_or_default();
        Tool {
            name: tool_name(short),
            title: Some(self.full_name.clone()),
            description: format!(
                "Similarity search over vector index {} (source table {}{key}): the rows nearest to query_text (or query_vector), with a score.",
                self.full_name, self.source_table
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query_text": { "type": "string", "description": "Text to search for (embedded by the index's endpoint)." },
                    "query_vector": { "type": "array", "items": { "type": "number" }, "description": "A query embedding, instead of query_text." },
                    "num_results": { "type": "integer", "minimum": 1, "maximum": max_results, "default": 10 },
                    "columns": { "type": "array", "items": { "type": "string" }, "description": "Columns to return (default: the key and text columns)." },
                    "filters": { "type": "object", "description": "Equality filters, column to value." }
                },
                "additionalProperties": false,
            }),
            read_only: true,
        }
    }
}

/// A SQL warehouse the caller may use (listComputes kind sql_warehouse).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warehouse {
    pub id: Uuid,
    pub name: String,
    pub running: bool,
}

impl Warehouse {
    pub fn from_catalog(v: &Value) -> Option<Self> {
        if v.get("kind").and_then(Value::as_str) != Some("sql_warehouse") {
            return None;
        }
        Some(Self {
            id: text(v, "id")?.parse().ok()?,
            name: text(v, "name").unwrap_or_default(),
            running: v.get("state").and_then(Value::as_str) == Some("running"),
        })
    }
}

/// The warehouse used when a call names none: a running one first, then
/// by name.
pub fn default_warehouse(warehouses: &[Warehouse]) -> Option<&Warehouse> {
    warehouses
        .iter()
        .min_by(|a, b| b.running.cmp(&a.running).then_with(|| a.name.cmp(&b.name)))
}

/// `execute_sql` over the caller's warehouses.
pub fn sql_tool(warehouses: &[Warehouse], max_rows: u32) -> Tool {
    let ids: Vec<String> = warehouses.iter().map(|w| w.id.to_string()).collect();
    let names: Vec<String> = warehouses
        .iter()
        .map(|w| format!("{} = {}", w.id, w.name))
        .collect();
    let default = default_warehouse(warehouses)
        .map(|w| format!(" Default: {}.", w.name))
        .unwrap_or_default();
    Tool {
        name: "execute_sql".into(),
        title: Some("Run read-only SQL".into()),
        description: format!(
            "Run one read-only SQL statement (a query) on a SQL warehouse as you and return its rows (at most {max_rows}). Writes are refused; tables need SELECT."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "statement": { "type": "string", "description": "One SELECT statement; tables as catalog.schema.table." },
                "warehouse_id": { "type": "string", "enum": ids, "description": format!("The SQL warehouse ({}).{default}", names.join(", ")) },
                "catalog": { "type": "string", "description": "Catalog for unqualified table names." },
                "schema": { "type": "string", "description": "Schema for unqualified table names." },
                "row_limit": { "type": "integer", "minimum": 1, "maximum": max_rows }
            },
            "required": ["statement"],
            "additionalProperties": false,
        }),
        read_only: true,
    }
}

/// `ask` of a Q&A space.
pub fn qa_tool(title: &str, description: Option<&str>) -> Tool {
    let about = description.map(|d| format!(" {d}")).unwrap_or_default();
    Tool {
        name: "ask".into(),
        title: Some(title.to_string()),
        description: format!(
            "Ask the Q&A space \"{title}\" a question in plain language.{about} Answers with SQL (marked trusted when it is a curated query) and an explanation."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "question": { "type": "string", "minLength": 1, "maxLength": 4000 },
                "conversation_id": { "type": "string", "format": "uuid", "description": "Continue an earlier conversation of yours (from a previous answer)." }
            },
            "required": ["question"],
            "additionalProperties": false,
        }),
        read_only: true,
    }
}

/// Privileges an error message may name.
const PRIVILEGES: &[&str] = &[
    "USE CATALOG",
    "USE SCHEMA",
    "READ METADATA",
    "READ VOLUME",
    "CAN_QUERY",
    "CAN_MANAGE",
    "CAN_USE",
    "CAN_RUN",
    "CAN_VIEW",
    "CAN_EDIT",
    "EXECUTE",
    "SELECT",
    "MODIFY",
    "BROWSE",
];

/// The privilege a refusal names, if any.
pub fn privilege_named(message: &str) -> Option<&'static str> {
    PRIVILEGES
        .iter()
        .filter_map(|p| message.find(p).map(|at| (at, *p)))
        .min_by_key(|(at, _)| *at)
        .map(|(_, p)| p)
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
