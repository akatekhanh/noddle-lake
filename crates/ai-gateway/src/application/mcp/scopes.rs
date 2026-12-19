//! Each scope's tools/list and tools/call, as the caller. Listings come
//! from the catalog and control plane read with the caller's catalog
//! session; a tool is listed only when the caller may run it.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{Caller, McpError, McpService, Server};
use crate::application::vector::VectorQuery;
use crate::domain::AiError;
use crate::domain::mcp::results::{MAX_RESULT_BYTES, ToolResult, table};
use crate::domain::mcp::tools::{
    FunctionDef, IndexDef, MAX_TOOLS, Scope, Tool, Warehouse, call_statement, default_warehouse,
    qa_tool, sql_tool,
};
use crate::domain::vector::MAX_RESULTS;
use crate::ports::mcp::{StatementOutcome, StatementRequest};

const NO_SESSION: &str = "FAILED_PRECONDITION: this control plane mints no catalog session, so the MCP server cannot read the catalog as you.";
const NO_WAREHOUSE: &str = "PERMISSION_DENIED: you have CAN_USE on no SQL warehouse of this workspace; ask for CAN_USE on one.";
/// Levels of a Q&A space that may ask it (CAN_RUN and above).
const RUN_LEVELS: &[&str] = &["CAN_RUN", "CAN_EDIT", "CAN_MANAGE", "IS_OWNER"];

fn invalid(m: impl Into<String>) -> McpError {
    McpError::Ai(AiError::Invalid(format!(
        "INVALID_PARAMETER_VALUE: {}",
        m.into()
    )))
}

fn string_arg(args: &Map<String, Value>, key: &str) -> Result<Option<String>, McpError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
    }
}

fn uint_arg(args: &Map<String, Value>, key: &str) -> Result<Option<u32>, McpError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| invalid(format!("{key} must be a positive integer"))),
    }
}

fn uuid_arg(args: &Map<String, Value>, key: &str) -> Result<Option<Uuid>, McpError> {
    string_arg(args, key)?
        .map(|s| {
            s.parse()
                .map_err(|_| invalid(format!("{key} must be a UUID")))
        })
        .transpose()
}

/// A failed statement: a permission refusal is an error naming the
/// privilege, anything else the tool's own failure.
fn failed(error_code: String, message: String) -> Result<ToolResult, McpError> {
    if error_code == "PERMISSION_DENIED" {
        return Err(AiError::PermissionDenied(message).into());
    }
    Ok(ToolResult::failed(format!("{error_code}: {message}")))
}

/// Whether a getEffectivePermissions answer lists `privilege`.
fn holds(effective: &Value, privilege: &str) -> bool {
    effective
        .get("privileges")
        .and_then(Value::as_array)
        .is_some_and(|ps| {
            ps.iter()
                .any(|p| p.get("privilege").and_then(Value::as_str) == Some(privilege))
        })
}

impl McpService {
    async fn catalog(&self, caller: &Caller) -> Result<String, AiError> {
        self.deps
            .backend
            .catalog_token(&caller.token)
            .await?
            .ok_or_else(|| AiError::FailedPrecondition(NO_SESSION.into()))
    }

    /// Whether the caller effectively holds EXECUTE on the function, as
    /// getEffectivePermissions answers it (the authorizer's word: MANAGE or
    /// ownership without USE SCHEMA, or MANAGE alone, is not EXECUTE).
    async fn may_execute(&self, catalog_token: &str, full: &str) -> Result<bool, AiError> {
        let answer = self
            .deps
            .backend
            .effective(catalog_token, "function", full)
            .await?;
        Ok(answer.is_some_and(|v| holds(&v, "EXECUTE")))
    }

    async fn usable_warehouses(&self, catalog_token: &str) -> Result<Vec<Warehouse>, AiError> {
        let found = self.deps.backend.warehouses(catalog_token).await?;
        Ok(found.iter().filter_map(Warehouse::from_catalog).collect())
    }

    /// The warehouse a call runs on: the call's, the URL's, else the
    /// caller's default.
    async fn warehouse(
        &self,
        server: &Server,
        catalog_token: &str,
        asked: Option<Uuid>,
    ) -> Result<Uuid, McpError> {
        if let Some(id) = asked.or(server.warehouse) {
            return Ok(id);
        }
        let usable = self.usable_warehouses(catalog_token).await?;
        default_warehouse(&usable)
            .map(|w| w.id)
            .ok_or_else(|| AiError::PermissionDenied(NO_WAREHOUSE.into()).into())
    }

    async fn run(
        &self,
        caller: &Caller,
        req: StatementRequest,
    ) -> Result<StatementOutcome, AiError> {
        self.deps.backend.execute(&caller.token, &req).await
    }

    pub(super) async fn list_scope(
        &self,
        caller: &Caller,
        server: &Server,
    ) -> Result<Vec<Tool>, AiError> {
        let ct = self.catalog(caller).await?;
        let b = &self.deps.backend;
        let tools: Vec<Tool> = match &server.scope {
            Scope::Functions { catalog, schema } => {
                let found = b.functions(&ct, catalog, schema).await?;
                // browse_only true rules EXECUTE out without asking; the
                // rest are asked exactly (MANAGE alone is not EXECUTE).
                let candidates = found
                    .iter()
                    .filter_map(FunctionDef::from_catalog)
                    .filter(|f| f.sql_body && f.browse_only != Some(true));
                let mut tools = Vec::new();
                for f in candidates {
                    if tools.len() == MAX_TOOLS {
                        break;
                    }
                    if self.may_execute(&ct, &f.full_name).await? {
                        tools.push(f.tool());
                    }
                }
                tools
            }
            Scope::VectorSearch { catalog, schema } => b
                .indexes(&ct)
                .await?
                .iter()
                .filter_map(IndexDef::from_catalog)
                .filter_map(|i| {
                    let short = i.short_in(catalog, schema)?.to_string();
                    Some(i.tool(&short, MAX_RESULTS))
                })
                .collect(),
            Scope::Sql => {
                let usable = self.usable_warehouses(&ct).await?;
                if usable.is_empty() {
                    vec![]
                } else {
                    vec![sql_tool(&usable, self.deps.settings.max_rows)]
                }
            }
            Scope::QaSpace { id } => match b.space(&ct, *id).await? {
                Some(space) => space_tool(&space).into_iter().collect(),
                None => vec![],
            },
        };
        Ok(tools.into_iter().take(MAX_TOOLS).collect())
    }

    pub(super) async fn call_scope(
        &self,
        caller: &Caller,
        server: &Server,
        name: &str,
        args: Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        match &server.scope {
            Scope::Functions { catalog, schema } => {
                let full = format!("{catalog}.{schema}.{name}");
                self.call_function(caller, server, &full, &args).await
            }
            Scope::VectorSearch { catalog, schema } => {
                let full = format!("{catalog}.{schema}.{name}");
                self.search(caller, &full, &args).await
            }
            Scope::Sql if name == "execute_sql" => self.execute_sql(caller, server, &args).await,
            Scope::QaSpace { id } if name == "ask" => self.ask(caller, *id, &args).await,
            _ => Err(McpError::UnknownTool(name.to_string())),
        }
    }

    async fn call_function(
        &self,
        caller: &Caller,
        server: &Server,
        full: &str,
        args: &Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        let ct = self.catalog(caller).await?;
        let unknown = || McpError::UnknownTool(full.to_string());
        let found = self
            .deps
            .backend
            .function(&ct, full)
            .await?
            .ok_or_else(unknown)?;
        let f = FunctionDef::from_catalog(&found).ok_or_else(unknown)?;
        if !f.sql_body {
            return Ok(ToolResult::failed(format!(
                "{full} has no SQL body; only SQL functions run through the MCP server"
            )));
        }
        if !self.may_execute(&ct, full).await? {
            return Err(AiError::PermissionDenied(format!(
                "PERMISSION_DENIED: you do not have EXECUTE on function {full}."
            ))
            .into());
        }
        let (statement, parameters) = call_statement(&f, args).map_err(invalid)?;
        let warehouse_id = self.warehouse(server, &ct, None).await?;
        let req = StatementRequest {
            warehouse_id,
            statement,
            catalog: None,
            schema: None,
            parameters,
            row_limit: 1,
        };
        match self.run(caller, req).await? {
            StatementOutcome::Succeeded { rows, .. } => {
                let value = rows
                    .into_iter()
                    .next()
                    .and_then(|r| r.into_iter().next())
                    .unwrap_or(Value::Null);
                Ok(ToolResult::json(
                    json!({ "function": full, "result": value }),
                ))
            }
            StatementOutcome::Failed {
                error_code,
                message,
            } => failed(error_code, message),
        }
    }

    async fn search(
        &self,
        caller: &Caller,
        full: &str,
        args: &Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        let query_vector = match args.get("query_vector") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .map(Value::as_f64)
                    .collect::<Option<Vec<f64>>>()
                    .ok_or_else(|| invalid("query_vector must be an array of numbers"))?,
            ),
            Some(_) => return Err(invalid("query_vector must be an array of numbers")),
        };
        let columns = match args.get("columns") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| v.as_str().map(String::from))
                .collect::<Option<Vec<String>>>()
                .ok_or_else(|| invalid("columns must be an array of strings"))?,
            Some(_) => return Err(invalid("columns must be an array of strings")),
        };
        let filters = match args.get("filters") {
            None | Some(Value::Null) => None,
            Some(Value::Object(m)) => Some(m.clone()),
            Some(_) => return Err(invalid("filters must be an object")),
        };
        let q = VectorQuery {
            token: caller.token.clone(),
            index: full.to_string(),
            query_text: string_arg(args, "query_text")?,
            query_vector,
            columns,
            num_results: uint_arg(args, "num_results")?.unwrap_or(10),
            filters,
        };
        match self.deps.vector.query(q).await {
            Ok(a) => Ok(table(a.columns, a.rows, false, MAX_RESULT_BYTES)),
            Err(AiError::NotFound(_)) => Err(McpError::UnknownTool(full.to_string())),
            Err(AiError::PermissionDenied(m)) if m.contains("SELECT on this table") => {
                Err(AiError::PermissionDenied(format!(
                    "PERMISSION_DENIED: you do not have SELECT on vector index {full}."
                ))
                .into())
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn execute_sql(
        &self,
        caller: &Caller,
        server: &Server,
        args: &Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        let statement = string_arg(args, "statement")?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| invalid("statement is required"))?;
        let max = self.deps.settings.max_rows.max(1);
        let row_limit = uint_arg(args, "row_limit")?.unwrap_or(max).clamp(1, max);
        let asked = uuid_arg(args, "warehouse_id")?;
        let ct = if asked.is_none() && server.warehouse.is_none() {
            Some(self.catalog(caller).await?)
        } else {
            None
        };
        let warehouse_id = self
            .warehouse(server, ct.as_deref().unwrap_or_default(), asked)
            .await?;
        let req = StatementRequest {
            warehouse_id,
            statement,
            catalog: string_arg(args, "catalog")?,
            schema: string_arg(args, "schema")?,
            parameters: vec![],
            row_limit,
        };
        match self.run(caller, req).await? {
            StatementOutcome::Succeeded {
                columns,
                rows,
                truncated,
            } => Ok(table(columns, rows, truncated, MAX_RESULT_BYTES)),
            StatementOutcome::Failed {
                error_code,
                message,
            } => failed(error_code, message),
        }
    }

    async fn ask(
        &self,
        caller: &Caller,
        space: Uuid,
        args: &Map<String, Value>,
    ) -> Result<ToolResult, McpError> {
        let question = string_arg(args, "question")?
            .filter(|q| !q.trim().is_empty())
            .ok_or_else(|| invalid("question is required"))?;
        let conversation = uuid_arg(args, "conversation_id")?;
        let a = self
            .deps
            .backend
            .ask_space(&caller.token, space, conversation, &question)
            .await?;
        if let Some((code, message)) = a.error {
            return failed(code, message);
        }
        Ok(ToolResult::json(json!({
            "conversation_id": a.conversation_id,
            "message_id": a.message_id,
            "status": a.status,
            "sql": a.sql,
            "explanation": a.explanation,
            "trusted": a.trusted,
            "trusted_question": a.trusted_question,
            "tables_used": a.tables_used,
            "warehouse_id": a.warehouse_id,
            "run_it_with": "execute_sql of the sql MCP server, on warehouse_id",
        })))
    }
}

/// The `ask` tool of a space the caller may run (getQaSpace JSON).
fn space_tool(space: &Value) -> Option<Tool> {
    let level = space.get("caller_level").and_then(Value::as_str)?;
    if !RUN_LEVELS.contains(&level) {
        return None;
    }
    let definition = space.get("definition");
    let field = |k: &str| {
        definition
            .and_then(|d| d.get(k))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    Some(qa_tool(
        field("title").unwrap_or("Q&A space"),
        field("description"),
    ))
}
