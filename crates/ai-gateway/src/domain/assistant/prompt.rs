//! The assistant's prompt templates, built in the gateway only: a system
//! message with the rules and the grounded schema (names, types and
//! comments of what the caller may browse), the browser's earlier turns,
//! then the mode's instruction with the caller's SQL, error or question.

use serde_json::{Value, json};

use super::grounding::TableMeta;
use super::{AssistantBody, Mode};

/// Most characters of the schema section.
pub const MAX_SCHEMA: usize = 60_000;

const RULES: &str = "You are the SQL assistant of a lakehouse SQL editor. \
The SQL dialect is DuckDB's, with three-part table names (catalog.schema.table). \
Use only the tables and columns listed under Schema below; when a question needs a table or \
column that is not listed, say that it is not available to you instead of inventing one. \
You cannot run SQL: never claim to have run a statement or to know its results; the user runs it. \
Write read-only statements (SELECT, WITH, DESCRIBE, SHOW) unless the user asks otherwise. \
Put SQL in one fenced ```sql block. \
A metric view is queried with MEASURE(<measure>) in the select list and GROUP BY over its dimensions. \
Keep explanations short and plain.";

/// One table in the schema section.
fn table_text(t: &TableMeta) -> String {
    let mut out = format!("- {} ({})", t.full_name, t.table_type.replace('_', " "));
    if let Some(c) = &t.comment {
        out.push_str(&format!(": {c}"));
    }
    out.push('\n');
    if let Some(m) = &t.metric {
        if let Some(source) = &m.source {
            out.push_str(&format!("  source: {source}\n"));
        }
        for (label, fields) in [("dimension", &m.dimensions), ("measure", &m.measures)] {
            for f in fields {
                out.push_str(&format!("  {label} {} = {}", f.name, f.expr));
                if let Some(c) = &f.comment {
                    out.push_str(&format!(" -- {c}"));
                }
                out.push('\n');
            }
        }
        return out;
    }
    for c in &t.columns {
        out.push_str(&format!("  {} {}", c.name, c.type_text));
        if let Some(comment) = &c.comment {
            out.push_str(&format!(" -- {comment}"));
        }
        out.push('\n');
    }
    out
}

/// The schema section: every grounded table, until the cap.
pub fn schema_text(tables: &[TableMeta]) -> String {
    if tables.is_empty() {
        return "Schema: no table metadata is available for this request. Ask the user which \
                tables to use rather than guessing names."
            .into();
    }
    let mut out =
        String::from("Schema (the tables the user may browse; names, types and comments only):\n");
    for t in tables {
        let text = table_text(t);
        if out.len() + text.len() > MAX_SCHEMA {
            out.push_str("- (more tables left out)\n");
            break;
        }
        out.push_str(&text);
    }
    out
}

fn editor_sql(body: &AssistantBody) -> String {
    let sql = body.sql.as_deref().unwrap_or_default().trim();
    format!("```sql\n{sql}\n```")
}

fn defaults_line(body: &AssistantBody) -> String {
    match body.context.defaults() {
        Some((c, s)) => format!("The editor's default catalog and schema: {c}.{s}.\n"),
        None => String::new(),
    }
}

/// The mode's instruction with the caller's input.
pub fn instruction(body: &AssistantBody) -> String {
    let question = body.question.as_deref().unwrap_or_default().trim();
    let defaults = defaults_line(body);
    match body.mode {
        Mode::Generate => format!(
            "{defaults}Write one SQL statement that answers this request, then at most three \
             sentences on how it works.\nRequest: {question}"
        ),
        Mode::Explain => format!(
            "{defaults}Explain what this SQL does, step by step and briefly. Do not rewrite it \
             unless it has a bug; then show the corrected statement.\n{}",
            editor_sql(body)
        ),
        Mode::Fix => format!(
            "{defaults}This statement failed. Give the corrected statement, then one or two \
             sentences on what was wrong.\n{}\nError: {}",
            editor_sql(body),
            body.error_message.as_deref().unwrap_or_default().trim()
        ),
        Mode::Optimize => format!(
            "{defaults}Rewrite this SQL to run faster or read simpler with exactly the same \
             result, then list the changes briefly. If it is already fine, say so and repeat it \
             unchanged.\n{}",
            editor_sql(body)
        ),
        Mode::Complete => {
            let (before, after) = body.around_cursor();
            format!(
                "{defaults}Complete the SQL at <cursor>. Answer with only the text to insert \
                 there: no code fence, no explanation.\n{before}<cursor>{after}"
            )
        }
        Mode::Chat => {
            let sql = body.sql.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let context = sql.map_or(String::new(), |_| {
                format!("The SQL in the editor:\n{}\n", editor_sql(body))
            });
            format!("{defaults}{context}{question}")
        }
    }
}

/// The chat messages sent to the endpoint.
pub fn messages(body: &AssistantBody, tables: &[TableMeta]) -> Vec<Value> {
    let mut out = vec![json!({
        "role": "system",
        "content": format!("{RULES}\n\n{}", schema_text(tables)),
    })];
    if body.mode == Mode::Chat {
        for t in &body.history {
            out.push(json!({ "role": t.role, "content": t.content }));
        }
    }
    out.push(json!({ "role": "user", "content": instruction(body) }));
    out
}

#[cfg(test)]
mod tests {
    use super::super::grounding::{ColumnMeta, FieldMeta, MetricMeta};
    use super::*;

    fn table(name: &str) -> TableMeta {
        TableMeta {
            full_name: name.into(),
            table_type: "MANAGED".into(),
            comment: Some("Orders placed online".into()),
            columns: vec![ColumnMeta {
                name: "amount".into(),
                type_text: "DECIMAL(10,2)".into(),
                comment: Some("Gross".into()),
            }],
            metric: None,
        }
    }

    fn body(v: Value) -> AssistantBody {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_system_message_carries_the_rules_and_the_schema() {
        let mut view = table("main.sales.revenue");
        view.table_type = "METRIC_VIEW".into();
        view.metric = Some(MetricMeta {
            source: Some("main.sales.orders".into()),
            dimensions: vec![],
            measures: vec![FieldMeta {
                name: "total".into(),
                expr: "SUM(amount)".into(),
                comment: None,
            }],
        });
        let b = body(json!({"mode": "generate", "question": "revenue by month",
            "context": {"catalog": "main", "schema": "sales"}}));
        let m = messages(&b, &[table("main.sales.orders"), view]);
        let system = m[0]["content"].as_str().unwrap();
        assert!(system.contains("You cannot run SQL"));
        assert!(system.contains("- main.sales.orders (MANAGED): Orders placed online"));
        assert!(system.contains("  amount DECIMAL(10,2) -- Gross"));
        assert!(system.contains("- main.sales.revenue (METRIC VIEW)"));
        assert!(system.contains("  measure total = SUM(amount)"));
        let user = m[1]["content"].as_str().unwrap();
        assert!(user.contains("default catalog and schema: main.sales"));
        assert!(user.ends_with("Request: revenue by month"));
    }

    #[test]
    fn each_mode_has_its_instruction() {
        let fix = body(json!({"mode": "fix", "sql": "selec 1", "error_message": "syntax error"}));
        let text = instruction(&fix);
        assert!(text.contains("```sql\nselec 1\n```") && text.ends_with("Error: syntax error"));
        let complete = body(json!({"mode": "complete", "sql": "select  from t", "cursor": 7}));
        assert!(instruction(&complete).ends_with("select <cursor> from t"));
        let chat = body(json!({"mode": "chat", "question": "why?", "history": [
            {"role": "user", "content": "earlier"}, {"role": "assistant", "content": "answer"}]}));
        let m = messages(&chat, &[]);
        assert_eq!(m.len(), 4);
        assert_eq!(m[1]["content"], "earlier");
        assert!(
            m[0]["content"]
                .as_str()
                .unwrap()
                .contains("no table metadata")
        );
    }
}
