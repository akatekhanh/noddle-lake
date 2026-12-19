//! The MCP backend double: the platform as the MCP server reaches it
//! (catalog listings, statements, Q&A answers, token exchange).

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::{Value, json};
use uuid::Uuid;

use lake_ai_gateway::domain::AiError;
use lake_ai_gateway::ports::mcp::{McpBackend, SpaceAnswer, StatementOutcome, StatementRequest};

use super::not_found;

/// The platform as the MCP server reaches it.
#[derive(Default)]
pub struct Backend {
    pub functions: Mutex<Vec<Value>>,
    pub indexes: Mutex<Vec<Value>>,
    pub warehouses: Mutex<Vec<Value>>,
    pub spaces: Mutex<BTreeMap<Uuid, Value>>,
    /// What every statement answers (default: one row `42`).
    pub outcome: Mutex<Option<StatementOutcome>>,
    pub statements: Mutex<Vec<StatementRequest>>,
    /// Personal access token -> the data token it exchanges for.
    pub pats: Mutex<BTreeMap<String, String>>,
    pub exchanges: Mutex<u32>,
    pub asked: Mutex<Vec<String>>,
    /// Effective privileges by full name; a function without an entry
    /// holds EXECUTE exactly when its browse_only is false.
    pub effective: Mutex<BTreeMap<String, Vec<String>>>,
}

#[async_trait::async_trait]
impl McpBackend for Backend {
    async fn data_token(&self, bearer: &str) -> Result<String, AiError> {
        *self.exchanges.lock().unwrap() += 1;
        self.pats
            .lock()
            .unwrap()
            .get(bearer)
            .cloned()
            .ok_or_else(|| AiError::Unauthenticated("UNAUTHENTICATED: unknown token".into()))
    }
    async fn catalog_token(&self, _: &str) -> Result<Option<String>, AiError> {
        Ok(Some("job:catalog-token".into()))
    }
    async fn functions(&self, _: &str, catalog: &str, schema: &str) -> Result<Vec<Value>, AiError> {
        let all = self.functions.lock().unwrap().clone();
        Ok(all
            .into_iter()
            .filter(|f| f["catalog_name"] == catalog && f["schema_name"] == schema)
            .collect())
    }
    async fn function(&self, _: &str, full_name: &str) -> Result<Option<Value>, AiError> {
        let all = self.functions.lock().unwrap().clone();
        Ok(all.into_iter().find(|f| f["full_name"] == full_name))
    }
    async fn effective(&self, _: &str, _: &str, full_name: &str) -> Result<Option<Value>, AiError> {
        let held = match self.effective.lock().unwrap().get(full_name) {
            Some(held) => held.clone(),
            None => {
                let all = self.functions.lock().unwrap().clone();
                let Some(f) = all.into_iter().find(|f| f["full_name"] == full_name) else {
                    return Ok(None);
                };
                if f["browse_only"] == false {
                    vec!["EXECUTE".into()]
                } else {
                    vec![]
                }
            }
        };
        let privileges: Vec<Value> = held
            .iter()
            .map(|p| json!({"privilege": p, "sources": []}))
            .collect();
        Ok(Some(json!({"principal": "bob", "privileges": privileges})))
    }
    async fn indexes(&self, _: &str) -> Result<Vec<Value>, AiError> {
        Ok(self.indexes.lock().unwrap().clone())
    }
    async fn warehouses(&self, _: &str) -> Result<Vec<Value>, AiError> {
        Ok(self.warehouses.lock().unwrap().clone())
    }
    async fn space(&self, _: &str, id: Uuid) -> Result<Option<Value>, AiError> {
        Ok(self.spaces.lock().unwrap().get(&id).cloned())
    }
    async fn execute(&self, _: &str, req: &StatementRequest) -> Result<StatementOutcome, AiError> {
        self.statements.lock().unwrap().push(req.clone());
        Ok(self
            .outcome
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(StatementOutcome::Succeeded {
                columns: vec!["result".into()],
                rows: vec![vec![json!(42)]],
                truncated: false,
            }))
    }
    async fn ask_space(
        &self,
        _: &str,
        space: Uuid,
        conversation: Option<Uuid>,
        question: &str,
    ) -> Result<SpaceAnswer, AiError> {
        self.asked.lock().unwrap().push(question.to_string());
        let def = self
            .spaces
            .lock()
            .unwrap()
            .get(&space)
            .cloned()
            .ok_or_else(not_found)?;
        Ok(SpaceAnswer {
            conversation_id: conversation.unwrap_or(Uuid::from_u128(5)),
            message_id: Some(Uuid::from_u128(6)),
            status: Some("answered".into()),
            sql: Some("SELECT region, SUM(amount) FROM main.sales.orders GROUP BY ALL".into()),
            explanation: Some("Revenue by region".into()),
            trusted: true,
            trusted_question: Some(question.to_string()),
            tables_used: vec!["main.sales.orders".into()],
            warehouse_id: def["definition"]["warehouse_id"]
                .as_str()
                .and_then(|w| w.parse().ok()),
            error: None,
        })
    }
}
