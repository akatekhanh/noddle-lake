//! Guardrails on the texts of a request or an answer: blocked keywords
//! (case-insensitive) refuse the call; personal data (email, phone, US SSN,
//! card number) is refused or masked as the endpoint says.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::config::{Guardrails, PiiMode};

/// Why a guardrail refused a text; names the guardrail, never the text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Blocked {
    #[error("blocked by guardrail blocked_keywords")]
    Keyword,
    #[error("blocked by guardrail pii ({0})")]
    Pii(&'static str),
}

/// (kind, pattern, mask), in the order they are applied: card numbers
/// before phone numbers, which they would otherwise partly match.
static PII: LazyLock<Vec<(&'static str, Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            "email",
            r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
            "[REDACTED_EMAIL]",
        ),
        ("card", r"\b(?:\d[ -]?){12,15}\d\b", "[REDACTED_CARD]"),
        ("ssn", r"\b\d{3}-\d{2}-\d{4}\b", "[REDACTED_SSN]"),
        (
            "phone",
            r"(?:\+\d{1,3}[ .-]?)?\(?\b\d{3}\)?[ .-]?\d{3}[ .-]?\d{4}\b",
            "[REDACTED_PHONE]",
        ),
    ]
    .into_iter()
    .filter_map(|(kind, pattern, mask)| Some((kind, Regex::new(pattern).ok()?, mask)))
    .collect()
});

impl Guardrails {
    /// Whether the guardrails do anything.
    pub fn is_active(&self) -> bool {
        !self.blocked_keywords.is_empty() || self.pii != PiiMode::None
    }

    /// One text checked, and masked when the mode is `mask`.
    pub fn apply(&self, text: &str) -> Result<String, Blocked> {
        let lower = text.to_lowercase();
        let hit = self
            .blocked_keywords
            .iter()
            .any(|k| !k.trim().is_empty() && lower.contains(&k.to_lowercase()));
        if hit {
            return Err(Blocked::Keyword);
        }
        let mut out = text.to_string();
        for (kind, re, mask) in PII.iter() {
            if !re.is_match(&out) {
                continue;
            }
            match self.pii {
                PiiMode::None => {}
                PiiMode::Block => return Err(Blocked::Pii(kind)),
                PiiMode::Mask => out = re.replace_all(&out, *mask).into_owned(),
            }
        }
        Ok(out)
    }

    /// Every text of an OpenAI-style request (messages, prompt, input) or
    /// answer (choices), checked and masked in place.
    pub fn apply_json(&self, body: &mut Value) -> Result<(), Blocked> {
        for key in ["messages", "prompt", "input", "choices"] {
            if let Some(v) = body.get_mut(key) {
                self.walk(v)?;
            }
        }
        Ok(())
    }

    fn walk(&self, v: &mut Value) -> Result<(), Blocked> {
        match v {
            Value::String(s) => *s = self.apply(s)?,
            Value::Array(items) => {
                for item in items {
                    self.walk(item)?;
                }
            }
            Value::Object(map) => {
                for (key, item) in map.iter_mut() {
                    if matches!(key.as_str(), "content" | "text" | "message" | "delta") {
                        self.walk(item)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rails(keywords: &[&str], pii: PiiMode) -> Guardrails {
        Guardrails {
            blocked_keywords: keywords.iter().map(|k| k.to_string()).collect(),
            pii,
        }
    }

    #[test]
    fn blocks_keywords_case_insensitively() {
        let g = rails(&["Project X"], PiiMode::None);
        assert_eq!(g.apply("tell me about PROJECT x"), Err(Blocked::Keyword));
        assert_eq!(g.apply("hello").unwrap(), "hello");
        assert!(Blocked::Keyword.to_string().contains("blocked_keywords"));
    }

    #[test]
    fn masks_or_blocks_personal_data() {
        let text =
            "mail a.b@example.com or call 555-123-4567, ssn 123-45-6789, card 4111 1111 1111 1111";
        let masked = rails(&[], PiiMode::Mask).apply(text).unwrap();
        assert_eq!(
            masked,
            "mail [REDACTED_EMAIL] or call [REDACTED_PHONE], ssn [REDACTED_SSN], card [REDACTED_CARD]"
        );
        assert_eq!(
            rails(&[], PiiMode::Block).apply("write to x@y.io"),
            Err(Blocked::Pii("email"))
        );
        assert_eq!(rails(&[], PiiMode::None).apply(text).unwrap(), text);
        assert!(!rails(&[], PiiMode::None).is_active());
    }

    #[test]
    fn walks_messages_prompts_inputs_and_choices() {
        let g = rails(&[], PiiMode::Mask);
        let mut body = json!({
            "model": "m",
            "messages": [{"role": "user", "content": "me@x.io"},
                         {"role": "user", "content": [{"type": "text", "text": "you@x.io"}]}],
            "input": ["a@b.co"],
            "choices": [{"message": {"content": "c@d.co"}}]
        });
        g.apply_json(&mut body).unwrap();
        let text = body.to_string();
        assert!(!text.contains('@'), "{text}");
        assert_eq!(body["model"], "m");
        let mut blocked = json!({"prompt": "secret plan"});
        assert_eq!(
            rails(&["plan"], PiiMode::None).apply_json(&mut blocked),
            Err(Blocked::Keyword)
        );
    }
}
