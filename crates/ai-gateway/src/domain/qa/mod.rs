//! Q&A spaces in the data plane (phase 16, business-spec ai.qa_spaces):
//! the space as the control plane describes it (`SpaceSession`, M1), the
//! conversations the gateway keeps (M2, never sent to the control plane),
//! request bodies and their rules. Trusted query matching is in `trusted`,
//! prompts and answer reading in `prompt`. Pure: no I/O.

pub mod prompt;
pub mod trusted;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AiError;

/// Most characters of a question, a conversation title and a comment.
pub const MAX_QUESTION: usize = 4_000;
pub const MAX_TITLE: usize = 200;
pub const MAX_COMMENT: usize = 2_000;
/// Rows the browser shows of an answer.
pub const PREVIEW_ROWS: u32 = 100;
/// Most messages a conversation keeps.
pub const MAX_MESSAGES: usize = 200;
/// Title of a conversation before its first question.
pub const UNTITLED: &str = "New conversation";

/// The asker's level on a space (business-spec workspace_objects qa_space).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    CanView,
    CanRun,
    CanEdit,
    CanManage,
    IsOwner,
}

impl Level {
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "CAN_VIEW" => Self::CanView,
            "CAN_RUN" => Self::CanRun,
            "CAN_EDIT" => Self::CanEdit,
            "CAN_MANAGE" => Self::CanManage,
            "IS_OWNER" => Self::IsOwner,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Asset {
    #[serde(rename = "type")]
    pub kind: String,
    pub full_name: String,
}

impl Asset {
    pub fn is_metric_view(&self) -> bool {
        self.kind == "metric_view"
    }
}

/// A trusted query's parameter, bound by the browser as a named statement
/// parameter (openapi QaParameter).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct TrustedQuery {
    pub question: String,
    pub sql: String,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Benchmark {
    pub question: String,
    pub expected_sql: String,
}

/// The space's definition (openapi QaSpaceDefinition), as the control
/// plane sends it to the gateway.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct SpaceDefinition {
    pub title: String,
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
    pub benchmarks: Vec<Benchmark>,
}

/// One space as the control plane answers for the asker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceSession {
    pub principal: String,
    pub space_id: Uuid,
    pub level: Level,
    pub definition: SpaceDefinition,
}

impl SpaceSession {
    /// CAN_RUN asks; refused with the reason otherwise.
    pub fn may_ask(&self) -> Result<(), AiError> {
        if self.level >= Level::CanRun {
            return Ok(());
        }
        Err(AiError::PermissionDenied(
            "PERMISSION_DENIED: you need CAN_RUN on this Q&A space to ask it questions.".into(),
        ))
    }

    /// CAN_EDIT curates (benchmarks, feedback review).
    pub fn may_curate(&self) -> Result<(), AiError> {
        if self.level >= Level::CanEdit {
            return Ok(());
        }
        Err(AiError::PermissionDenied(
            "PERMISSION_DENIED: you need CAN_EDIT on this Q&A space to run its benchmarks or read its feedback.".into(),
        ))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChartType {
    Bar,
    Line,
    Area,
    Pie,
    Kpi,
    Table,
}

/// A chart suggestion (openapi QaChart).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Chart {
    #[serde(rename = "type")]
    pub kind: ChartType,
    pub x: Option<String>,
    pub y: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    Up,
    Down,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Feedback {
    pub rating: Rating,
    pub comment: Option<String>,
    pub at: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Answered,
    NoSql,
    Failed,
}

impl MessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::NoSql => "no_sql",
            Self::Failed => "failed",
        }
    }
}

/// One question and its answer (openapi QaMessage). Never a row.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Message {
    pub id: Uuid,
    pub question: String,
    pub status: MessageStatus,
    pub sql: Option<String>,
    pub explanation: Option<String>,
    pub trusted: bool,
    pub trusted_question: Option<String>,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    pub chart: Option<Chart>,
    #[serde(default)]
    pub tables_used: Vec<String>,
    pub error_message: Option<String>,
    pub created_at: i64,
    pub feedback: Option<Feedback>,
}

/// A conversation of one asker in one space (openapi QaConversation).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Conversation {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub space_id: Uuid,
    /// The asker's principal id (the data token's subject).
    pub owner: Uuid,
    /// The asker's name, for the curators' feedback review.
    pub asker: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub messages: Vec<Message>,
}

impl Conversation {
    /// Adds an answered question; the first one titles the conversation.
    pub fn push(&mut self, m: Message) {
        if self.title == UNTITLED && self.messages.is_empty() {
            self.title = clip(&m.question, 80);
        }
        self.updated_at = m.created_at;
        self.messages.push(m);
        if self.messages.len() > MAX_MESSAGES {
            let extra = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..extra);
        }
    }
}

/// `text` on one line, at most `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    format!("{}...", one.chars().take(max).collect::<String>())
}

fn invalid(message: &str) -> AiError {
    AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {message}"))
}

/// createQaConversation's body.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct NewConversation {
    #[serde(default)]
    pub title: Option<String>,
}

impl NewConversation {
    /// The title, trimmed, or UNTITLED.
    pub fn title(&self) -> Result<String, AiError> {
        let t = self.title.as_deref().map(str::trim).unwrap_or_default();
        if t.chars().count() > MAX_TITLE {
            return Err(invalid(&format!("title is at most {MAX_TITLE} characters")));
        }
        Ok(if t.is_empty() {
            UNTITLED.into()
        } else {
            t.into()
        })
    }
}

/// askQaSpace's body.
#[derive(Clone, Debug, Deserialize)]
pub struct AskBody {
    pub content: String,
}

impl AskBody {
    /// The question, trimmed.
    pub fn question(&self) -> Result<String, AiError> {
        let q = self.content.trim();
        if q.is_empty() || q.chars().count() > MAX_QUESTION {
            return Err(invalid(&format!(
                "content is a question of 1 to {MAX_QUESTION} characters"
            )));
        }
        Ok(q.to_string())
    }
}

/// rateQaMessage's body.
#[derive(Clone, Debug, Deserialize)]
pub struct FeedbackBody {
    pub rating: Rating,
    #[serde(default)]
    pub comment: Option<String>,
}

impl FeedbackBody {
    pub fn feedback(&self, at: i64) -> Result<Feedback, AiError> {
        let comment = self
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty());
        if comment.is_some_and(|c| c.chars().count() > MAX_COMMENT) {
            return Err(invalid(&format!(
                "comment is at most {MAX_COMMENT} characters"
            )));
        }
        Ok(Feedback {
            rating: self.rating,
            comment: comment.map(String::from),
            at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(q: &str, at: i64) -> Message {
        Message {
            id: Uuid::new_v4(),
            question: q.into(),
            status: MessageStatus::NoSql,
            sql: None,
            explanation: None,
            trusted: false,
            trusted_question: None,
            parameters: vec![],
            chart: None,
            tables_used: vec![],
            error_message: None,
            created_at: at,
            feedback: None,
        }
    }

    #[test]
    fn bodies_are_checked() {
        let ask: AskBody = serde_json::from_value(json!({"content": "  top regions? "})).unwrap();
        assert_eq!(ask.question().unwrap(), "top regions?");
        let blank: AskBody = serde_json::from_value(json!({"content": " "})).unwrap();
        assert!(blank.question().is_err());
        let fb: FeedbackBody =
            serde_json::from_value(json!({"rating": "down", "comment": " "})).unwrap();
        assert_eq!(fb.feedback(5).unwrap().comment, None);
        assert!(serde_json::from_value::<FeedbackBody>(json!({"rating": "meh"})).is_err());
        assert_eq!(NewConversation::default().title().unwrap(), UNTITLED);
    }

    #[test]
    fn the_first_question_titles_a_conversation() {
        let mut c = Conversation {
            id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
            space_id: Uuid::new_v4(),
            owner: Uuid::new_v4(),
            asker: "ann".into(),
            title: UNTITLED.into(),
            created_at: 1,
            updated_at: 1,
            messages: vec![],
        };
        c.push(message("Revenue\nby region", 2));
        c.push(message("and by month?", 3));
        assert_eq!(c.title, "Revenue by region");
        assert_eq!(c.updated_at, 3);
        assert!(Level::parse("CAN_RUN").unwrap() > Level::CanView);
    }
}
