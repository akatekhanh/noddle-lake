//! The Q&A space definition (openapi QaSpaceDefinition) and its rules:
//! sizes, three-part asset names, identifier parameter names that the
//! trusted query's SQL names as `:name`, and no blank question or SQL.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::dashboards::is_identifier;
use lake_kernel::domain::DomainError;

pub const MAX_TITLE: usize = 200;
pub const MAX_DESCRIPTION: usize = 2_000;
pub const MAX_ASSETS: usize = 30;
pub const MAX_INSTRUCTIONS: usize = 20_000;
pub const MAX_TRUSTED: usize = 50;
pub const MAX_PARAMETERS: usize = 10;
pub const MAX_SAMPLES: usize = 10;
pub const MAX_BENCHMARKS: usize = 50;
pub const MAX_QUESTION: usize = 1_000;
pub const MAX_SAMPLE: usize = 500;
pub const MAX_SQL: usize = 20_000;
/// Longest catalog, schema or table name part.
const MAX_NAME_PART: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    Table,
    View,
    MetricView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    #[serde(rename = "type")]
    pub kind: AssetType,
    pub full_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    String,
    Number,
    Date,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedParameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ParamType,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedQuery {
    pub question: String,
    pub sql: String,
    #[serde(default)]
    pub parameters: Vec<TrustedParameter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Benchmark {
    pub question: String,
    pub expected_sql: String,
}

/// openapi QaSpaceDefinition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub warehouse_id: Option<Uuid>,
    #[serde(default)]
    pub chat_endpoint: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub trusted_queries: Vec<TrustedQuery>,
    #[serde(default)]
    pub sample_questions: Vec<String>,
    #[serde(default)]
    pub benchmarks: Vec<Benchmark>,
}

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// 1 to `max` characters after trimming.
fn text(what: &str, s: &str, max: usize) -> Result<(), DomainError> {
    let n = chars(s.trim());
    if n == 0 || n > max {
        return Err(invalid(format!("{what} must be 1 to {max} characters")));
    }
    Ok(())
}

fn at_most<T>(what: &str, items: &[T], max: usize) -> Result<(), DomainError> {
    if items.len() > max {
        return Err(invalid(format!("{what} has at most {max} entries")));
    }
    Ok(())
}

/// `catalog.schema.name`: three non-blank parts without whitespace.
fn three_part(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= MAX_NAME_PART && !p.contains(char::is_whitespace))
}

/// Whether `sql` names `:name` (a named statement parameter).
fn names_parameter(sql: &str, name: &str) -> bool {
    let needle = format!(":{name}");
    sql.match_indices(&needle).any(|(i, _)| {
        let before = sql[..i].chars().next_back();
        let after = sql[i + needle.len()..].chars().next();
        before != Some(':') && after.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}

impl Definition {
    /// Parse and check a body; text fields are trimmed, blank optional
    /// ones dropped.
    pub fn parse(raw: serde_json::Value) -> Result<Self, DomainError> {
        let d: Definition = serde_json::from_value(raw)
            .map_err(|e| invalid(format!("the Q&A space definition is malformed: {e}")))?;
        let d = d.normalized();
        d.validate()?;
        Ok(d)
    }

    fn normalized(mut self) -> Self {
        let trimmed = |s: Option<String>| s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        self.title = self.title.trim().to_string();
        self.description = trimmed(self.description);
        self.chat_endpoint = trimmed(self.chat_endpoint);
        self.instructions = trimmed(self.instructions);
        for a in &mut self.assets {
            a.full_name = a.full_name.trim().to_string();
        }
        for q in &mut self.sample_questions {
            *q = q.trim().to_string();
        }
        self
    }

    /// Every rule; the first problem is reported.
    pub fn validate(&self) -> Result<(), DomainError> {
        text("title", &self.title, MAX_TITLE)?;
        if let Some(d) = &self.description
            && chars(d) > MAX_DESCRIPTION
        {
            return Err(invalid(format!(
                "description is longer than {MAX_DESCRIPTION} characters"
            )));
        }
        if let Some(e) = &self.chat_endpoint {
            text("chat_endpoint", e, MAX_NAME_PART)?;
        }
        if let Some(i) = &self.instructions
            && chars(i) > MAX_INSTRUCTIONS
        {
            return Err(invalid(format!(
                "instructions are longer than {MAX_INSTRUCTIONS} characters"
            )));
        }
        self.check_assets()?;
        self.check_trusted()?;
        at_most("sample_questions", &self.sample_questions, MAX_SAMPLES)?;
        for q in &self.sample_questions {
            text("a sample question", q, MAX_SAMPLE)?;
        }
        at_most("benchmarks", &self.benchmarks, MAX_BENCHMARKS)?;
        for (i, b) in self.benchmarks.iter().enumerate() {
            text(
                &format!("benchmarks[{i}].question"),
                &b.question,
                MAX_QUESTION,
            )?;
            text(
                &format!("benchmarks[{i}].expected_sql"),
                &b.expected_sql,
                MAX_SQL,
            )?;
        }
        Ok(())
    }

    fn check_assets(&self) -> Result<(), DomainError> {
        at_most("assets", &self.assets, MAX_ASSETS)?;
        for (i, a) in self.assets.iter().enumerate() {
            if !three_part(&a.full_name) {
                return Err(invalid(format!(
                    "assets[{i}].full_name {:?} must be catalog.schema.name",
                    a.full_name
                )));
            }
            let repeated = self.assets[..i]
                .iter()
                .any(|b| b.full_name.eq_ignore_ascii_case(&a.full_name));
            if repeated {
                return Err(invalid(format!("assets[{i}] repeats {}", a.full_name)));
            }
        }
        Ok(())
    }

    fn check_trusted(&self) -> Result<(), DomainError> {
        at_most("trusted_queries", &self.trusted_queries, MAX_TRUSTED)?;
        for (i, t) in self.trusted_queries.iter().enumerate() {
            let at = format!("trusted_queries[{i}]");
            text(&format!("{at}.question"), &t.question, MAX_QUESTION)?;
            text(&format!("{at}.sql"), &t.sql, MAX_SQL)?;
            at_most(&format!("{at}.parameters"), &t.parameters, MAX_PARAMETERS)?;
            for (j, p) in t.parameters.iter().enumerate() {
                if !is_identifier(&p.name) {
                    return Err(invalid(format!(
                        "{at}.parameters[{j}].name {:?} must be an identifier ([A-Za-z_][A-Za-z0-9_]*, at most 64 characters)",
                        p.name
                    )));
                }
                if t.parameters[..j].iter().any(|q| q.name == p.name) {
                    return Err(invalid(format!("{at} repeats parameter {}", p.name)));
                }
                if !names_parameter(&t.sql, &p.name) {
                    return Err(invalid(format!(
                        "{at}.sql does not name parameter :{}",
                        p.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// What a caller below CAN_EDIT sees: no instructions, trusted queries
    /// or benchmarks.
    pub fn without_curation(&self) -> Definition {
        Definition {
            instructions: None,
            trusted_queries: vec![],
            benchmarks: vec![],
            ..self.clone()
        }
    }
}
