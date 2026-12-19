//! The Q&A space prompt, built in the gateway only: a system message with
//! the rules, the space's instructions, its trusted queries as examples and
//! the grounded schema (names, types and comments of the assets the asker
//! may browse - the SQL assistant's schema section), then the
//! conversation's earlier turns and the question. And how an answer is
//! read back: the SQL block, a `Chart:` line, the explanation.

use serde_json::{Value, json};

use super::super::assistant::Mode;
use super::super::assistant::answer::parse;
use super::super::assistant::grounding::TableMeta;
use super::super::assistant::prompt::schema_text;
use super::{Chart, ChartType, Message, SpaceDefinition, clip};

/// Most characters of the instructions and of each example's SQL.
pub const MAX_INSTRUCTIONS: usize = 20_000;
pub const MAX_EXAMPLE_SQL: usize = 4_000;
/// Most trusted queries shown as examples, and earlier turns sent.
pub const MAX_EXAMPLES: usize = 20;
pub const MAX_TURNS: usize = 6;

const RULES: &str = "You answer business questions over a curated set of lakehouse tables by \
writing one SQL query. The SQL dialect is DuckDB's, with three-part table names \
(catalog.schema.table). Use only the tables and columns listed under Schema below; when the \
question needs data that is not listed, say so in one sentence and write no SQL. \
You cannot run SQL: never claim to know its results; the user's browser runs it. \
Write one read-only statement (SELECT or WITH). \
A metric view is queried with MEASURE(<measure>) in the select list and GROUP BY over its \
dimensions; never SELECT * from it. \
Answer in this shape: one fenced ```sql block; then, when a chart helps, one line \
`Chart: <bar|line|area|pie|kpi|table> x=<column> y=<column>` naming result columns; then at \
most two short sentences saying what the result shows.";

fn instructions_text(def: &SpaceDefinition) -> String {
    match def.instructions.as_deref().map(str::trim) {
        Some(i) if !i.is_empty() => {
            let i: String = i.chars().take(MAX_INSTRUCTIONS).collect();
            format!("Instructions from the space's curators:\n{i}\n\n")
        }
        _ => String::new(),
    }
}

fn examples_text(def: &SpaceDefinition) -> String {
    if def.trusted_queries.is_empty() {
        return String::new();
    }
    let mut out = String::from("Examples of questions with their approved SQL:\n");
    for t in def.trusted_queries.iter().take(MAX_EXAMPLES) {
        let sql: String = t.sql.trim().chars().take(MAX_EXAMPLE_SQL).collect();
        out.push_str(&format!(
            "Q: {}\n```sql\n{sql}\n```\n",
            clip(&t.question, 500)
        ));
    }
    out.push('\n');
    out
}

/// What an earlier answer said, as the assistant turn.
fn turn(m: &Message) -> String {
    let mut out = String::new();
    if let Some(sql) = &m.sql {
        out.push_str(&format!("```sql\n{sql}\n```\n"));
    }
    if let Some(e) = &m.explanation {
        out.push_str(e);
    }
    if out.is_empty() {
        out.push_str("(no answer)");
    }
    out
}

/// The chat messages sent to the endpoint.
pub fn messages(
    def: &SpaceDefinition,
    tables: &[TableMeta],
    history: &[Message],
    question: &str,
) -> Vec<Value> {
    let system = format!(
        "{RULES}\n\nSpace: {}\n\n{}{}{}",
        clip(&def.title, 200),
        instructions_text(def),
        examples_text(def),
        schema_text(tables)
    );
    let mut out = vec![json!({ "role": "system", "content": system })];
    let skip = history.len().saturating_sub(MAX_TURNS);
    for m in &history[skip..] {
        out.push(json!({ "role": "user", "content": m.question }));
        out.push(json!({ "role": "assistant", "content": turn(m) }));
    }
    out.push(json!({ "role": "user", "content": question }));
    out
}

/// An answer read back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub sql: Option<String>,
    pub explanation: Option<String>,
    pub chart: Option<Chart>,
}

fn chart_type(word: &str) -> Option<ChartType> {
    Some(match word.to_ascii_lowercase().as_str() {
        "bar" => ChartType::Bar,
        "line" => ChartType::Line,
        "area" => ChartType::Area,
        "pie" => ChartType::Pie,
        "kpi" => ChartType::Kpi,
        "table" => ChartType::Table,
        _ => return None,
    })
}

/// A `Chart: <type> x=<col> y=<col>` line (backticks allowed).
fn chart_line(line: &str) -> Option<Chart> {
    let rest = line.trim().trim_matches('`').trim();
    let rest = rest
        .strip_prefix("Chart:")
        .or_else(|| rest.strip_prefix("chart:"))?;
    let mut parts = rest.split_whitespace();
    let kind = chart_type(parts.next()?)?;
    let (mut x, mut y) = (None, None);
    for p in parts {
        let column =
            |v: &str| Some(v.trim_matches(['"', ',', '`']).to_string()).filter(|c| !c.is_empty());
        if let Some(v) = p.strip_prefix("x=") {
            x = column(v);
        } else if let Some(v) = p.strip_prefix("y=") {
            y = column(v);
        }
    }
    Some(Chart { kind, x, y })
}

/// The SQL block, the chart line and the rest as the explanation.
pub fn read(text: &str) -> Reading {
    let answer = parse(Mode::Generate, text);
    let mut chart = None;
    let explanation = answer.explanation.map(|e| {
        e.lines()
            .filter(|l| {
                let found = chart_line(l);
                let is_chart = found.is_some();
                if chart.is_none() {
                    chart = found;
                }
                !is_chart
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    });
    Reading {
        sql: answer.sql,
        explanation: explanation.filter(|e| !e.is_empty()),
        chart,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MessageStatus, TrustedQuery};
    use super::*;
    use uuid::Uuid;

    fn space() -> SpaceDefinition {
        SpaceDefinition {
            title: "Sales".into(),
            instructions: Some("Fiscal years start in April.".into()),
            trusted_queries: vec![TrustedQuery {
                question: "Revenue by region".into(),
                sql: "SELECT region, MEASURE(total) FROM main.sales.revenue GROUP BY 1".into(),
                parameters: vec![],
            }],
            ..SpaceDefinition::default()
        }
    }

    #[test]
    fn the_prompt_carries_instructions_examples_schema_and_turns() {
        let earlier = Message {
            id: Uuid::new_v4(),
            question: "orders last week".into(),
            status: MessageStatus::Answered,
            sql: Some("SELECT count(*) FROM main.sales.orders".into()),
            explanation: Some("Counts orders.".into()),
            trusted: false,
            trusted_question: None,
            parameters: vec![],
            chart: None,
            tables_used: vec![],
            error_message: None,
            created_at: 1,
            feedback: None,
        };
        let m = messages(&space(), &[], &[earlier], "and by region?");
        let system = m[0]["content"].as_str().unwrap();
        assert!(system.contains("You cannot run SQL"));
        assert!(system.contains("Fiscal years start in April."));
        assert!(system.contains("Q: Revenue by region\n```sql\nSELECT region"));
        assert!(system.contains("no table metadata"));
        assert_eq!(m[1]["content"], "orders last week");
        assert!(
            m[2]["content"]
                .as_str()
                .unwrap()
                .contains("SELECT count(*)")
        );
        assert_eq!(m[3]["content"], "and by region?");
    }

    #[test]
    fn an_answer_reads_as_sql_chart_and_explanation() {
        let r = read(
            "```sql\nSELECT region, sum(amount) AS revenue FROM t GROUP BY 1\n```\n`Chart: bar x=region y=revenue`\nRevenue per region.",
        );
        assert!(r.sql.unwrap().starts_with("SELECT region"));
        assert_eq!(
            r.chart,
            Some(Chart {
                kind: ChartType::Bar,
                x: Some("region".into()),
                y: Some("revenue".into())
            })
        );
        assert_eq!(r.explanation.as_deref(), Some("Revenue per region."));
        let none = read("That data is not available in this space.");
        assert_eq!(none.sql, None);
        assert_eq!(none.chart, None);
        assert!(read("Chart: sparkle x=a").chart.is_none());
    }
}
