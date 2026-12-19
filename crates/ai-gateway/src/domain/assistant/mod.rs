//! The SQL assistant (phase 15, business-spec ai.sql_assistant): what a
//! request may carry, the metadata it is grounded in (`grounding`), the
//! table names a statement reads (`refs`), the prompt templates (`prompt`)
//! and how an answer is read back (`answer`). Pure: no I/O.

pub mod answer;
pub mod grounding;
pub mod prompt;
pub mod refs;

use serde::Deserialize;

use super::AiError;

/// Most characters of the editor's SQL sent along.
pub const MAX_SQL: usize = 100_000;
/// Most characters of a question or an error message.
pub const MAX_TEXT: usize = 8_000;
/// Most tables named in `context.tables`.
pub const MAX_CONTEXT_TABLES: usize = 20;
/// Most earlier turns of a chat, and characters of each.
pub const MAX_HISTORY: usize = 20;
pub const MAX_TURN: usize = 16_000;

/// What the caller asks for.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// A free question, with the editor's SQL as context.
    Chat,
    /// Write SQL for `question`.
    Generate,
    /// Explain `sql`.
    Explain,
    /// Fix `sql` from `error_message`.
    Fix,
    /// Make `sql` faster or simpler, same result.
    Optimize,
    /// The text to insert at `cursor` in `sql`.
    Complete,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Generate => "generate",
            Self::Explain => "explain",
            Self::Fix => "fix",
            Self::Optimize => "optimize",
            Self::Complete => "complete",
        }
    }
}

/// Where the editor stands: its default catalog and schema, and tables the
/// caller points at (`catalog.schema.table`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Context {
    pub catalog: Option<String>,
    pub schema: Option<String>,
    #[serde(default)]
    pub tables: Vec<String>,
}

impl Context {
    /// The default catalog and schema, when both are set.
    pub fn defaults(&self) -> Option<(&str, &str)> {
        let c = self.catalog.as_deref().filter(|c| !c.is_empty())?;
        let s = self.schema.as_deref().filter(|s| !s.is_empty())?;
        Some((c, s))
    }
}

/// One earlier turn of the conversation (kept by the browser only).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Turn {
    pub role: String,
    pub content: String,
}

/// askSqlAssistant's body.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct AssistantBody {
    pub mode: Mode,
    pub sql: Option<String>,
    pub error_message: Option<String>,
    /// Offset in `sql`, in UTF-16 code units (as the browser's editor counts).
    pub cursor: Option<usize>,
    pub question: Option<String>,
    #[serde(default)]
    pub context: Context,
    /// A serving endpoint to call instead of the workspace's chat default.
    pub endpoint: Option<String>,
    #[serde(default)]
    pub history: Vec<Turn>,
}

fn invalid(message: &str) -> AiError {
    AiError::Invalid(format!("INVALID_PARAMETER_VALUE: {message}"))
}

fn present(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

fn capped(value: Option<&str>, max: usize, name: &str) -> Result<(), AiError> {
    match value {
        Some(v) if v.chars().count() > max => {
            Err(invalid(&format!("{name} is at most {max} characters")))
        }
        _ => Ok(()),
    }
}

impl AssistantBody {
    /// The fields each mode needs, and the size caps.
    pub fn validate(&self) -> Result<(), AiError> {
        capped(self.sql.as_deref(), MAX_SQL, "sql")?;
        capped(self.question.as_deref(), MAX_TEXT, "question")?;
        capped(self.error_message.as_deref(), MAX_TEXT, "error_message")?;
        if self.context.tables.len() > MAX_CONTEXT_TABLES {
            return Err(invalid(&format!(
                "context.tables names at most {MAX_CONTEXT_TABLES} tables"
            )));
        }
        if self.history.len() > MAX_HISTORY {
            return Err(invalid(&format!("history has at most {MAX_HISTORY} turns")));
        }
        for t in &self.history {
            if t.role != "user" && t.role != "assistant" {
                return Err(invalid("a history turn's role is user or assistant"));
            }
            capped(Some(&t.content), MAX_TURN, "a history turn")?;
        }
        let sql = present(self.sql.as_deref());
        match self.mode {
            Mode::Chat | Mode::Generate if !present(self.question.as_deref()) => {
                Err(invalid(&format!("{} needs a question", self.mode.as_str())))
            }
            Mode::Explain | Mode::Optimize | Mode::Fix if !sql => {
                Err(invalid(&format!("{} needs sql", self.mode.as_str())))
            }
            Mode::Fix if !present(self.error_message.as_deref()) => Err(invalid(
                "fix needs the error_message the statement failed with",
            )),
            Mode::Complete => match self.cursor {
                Some(c) if c <= utf16_len(self.sql.as_deref().unwrap_or_default()) => Ok(()),
                Some(_) => Err(invalid("cursor is past the end of sql")),
                None => Err(invalid("complete needs sql and a cursor")),
            },
            _ => Ok(()),
        }
    }

    /// `sql` split at the cursor (complete mode).
    pub fn around_cursor(&self) -> (&str, &str) {
        let sql = self.sql.as_deref().unwrap_or_default();
        split_utf16(sql, self.cursor.unwrap_or(0))
    }
}

fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `s` split at UTF-16 offset `at` (rounded down to a character boundary).
pub fn split_utf16(s: &str, at: usize) -> (&str, &str) {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        if units + c.len_utf16() > at {
            return s.split_at(i);
        }
        units += c.len_utf16();
    }
    (s, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(v: serde_json::Value) -> AssistantBody {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn each_mode_needs_its_fields() {
        assert!(
            body(json!({"mode": "generate", "question": "top customers"}))
                .validate()
                .is_ok()
        );
        assert!(body(json!({"mode": "generate"})).validate().is_err());
        assert!(
            body(json!({"mode": "explain", "sql": " "}))
                .validate()
                .is_err()
        );
        assert!(
            body(json!({"mode": "fix", "sql": "select 1"}))
                .validate()
                .is_err()
        );
        assert!(
            body(json!({"mode": "fix", "sql": "select 1", "error_message": "boom"}))
                .validate()
                .is_ok()
        );
        assert!(
            body(json!({"mode": "complete", "sql": "sel", "cursor": 3}))
                .validate()
                .is_ok()
        );
        assert!(
            body(json!({"mode": "complete", "sql": "sel", "cursor": 4}))
                .validate()
                .is_err()
        );
        let history = json!([{"role": "system", "content": "x"}]);
        let b = body(json!({"mode": "chat", "question": "q", "history": history}));
        assert!(b.validate().is_err(), "only user and assistant turns");
        assert!(serde_json::from_value::<AssistantBody>(json!({"mode": "run"})).is_err());
    }

    #[test]
    fn the_cursor_counts_utf16_units() {
        assert_eq!(split_utf16("a€b", 2), ("a€", "b"));
        assert_eq!(split_utf16("a😀b", 3), ("a😀", "b"));
        assert_eq!(
            split_utf16("a😀b", 2),
            ("a", "😀b"),
            "inside a pair: before it"
        );
        assert_eq!(split_utf16("ab", 9), ("ab", ""));
    }
}
