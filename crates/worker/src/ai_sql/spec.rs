//! The task functions (business-spec ai.ai_functions): their names, the
//! instruction each sends with a row, and how the model's answer becomes the
//! function's value. Pure: no engine, no network.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Most labels one call of ai_classify, ai_extract or ai_mask takes.
pub const MAX_LABELS: usize = 50;
/// ai_summarize's default word budget.
pub const DEFAULT_SUMMARY_WORDS: i64 = 50;

/// A task function: a fixed instruction on the workspace's default endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Task {
    Gen,
    Classify,
    Extract,
    Summarize,
    Translate,
    Mask,
    Similarity,
    Sentiment,
    FixGrammar,
}

impl Task {
    pub const ALL: [Task; 9] = [
        Task::Gen,
        Task::Classify,
        Task::Extract,
        Task::Summarize,
        Task::Translate,
        Task::Mask,
        Task::Similarity,
        Task::Sentiment,
        Task::FixGrammar,
    ];

    /// The SQL name.
    pub fn function(self) -> &'static str {
        match self {
            Task::Gen => "ai_gen",
            Task::Classify => "ai_classify",
            Task::Extract => "ai_extract",
            Task::Summarize => "ai_summarize",
            Task::Translate => "ai_translate",
            Task::Mask => "ai_mask",
            Task::Similarity => "ai_similarity",
            Task::Sentiment => "ai_analyze_sentiment",
            Task::FixGrammar => "ai_fix_grammar",
        }
    }

    pub fn from_function(name: &str) -> Option<Task> {
        Task::ALL.into_iter().find(|t| t.function() == name)
    }

    /// Calls an embeddings endpoint (else a chat one).
    pub fn embeds(self) -> bool {
        self == Task::Similarity
    }
}

/// The workspace's default endpoints (metastore AiFunctionSettings, M1).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct AiDefaults {
    #[serde(default)]
    pub chat_endpoint: Option<String>,
    #[serde(default)]
    pub embedding_endpoint: Option<String>,
    #[serde(default)]
    pub task_endpoints: BTreeMap<String, String>,
}

impl AiDefaults {
    /// The endpoint `task` calls: its override, else the chat or embedding default.
    pub fn endpoint_for(&self, task: Task) -> Option<&str> {
        let fallback = if task.embeds() {
            &self.embedding_endpoint
        } else {
            &self.chat_endpoint
        };
        self.task_endpoints
            .get(task.function())
            .or(fallback.as_ref())
            .map(String::as_str)
            .filter(|n| !n.trim().is_empty())
    }
}

/// The per-row argument besides the text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TaskArg {
    None,
    Labels(Vec<String>),
    MaxWords(i64),
    Language(String),
}

/// Labels from a list or a comma-separated string: trimmed, distinct, in order.
pub fn labels(raw: &[String], task: Task) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for l in raw.iter().flat_map(|r| r.split(',')) {
        let l = l.trim();
        if !l.is_empty() && !out.iter().any(|o| o == l) {
            out.push(l.to_string());
        }
    }
    let least = if task == Task::Classify { 2 } else { 1 };
    if out.len() < least || out.len() > MAX_LABELS {
        return Err(format!(
            "labels must name {least} to {MAX_LABELS} distinct labels"
        ));
    }
    Ok(out)
}

fn instruction(task: Task, arg: &TaskArg) -> Option<String> {
    let list = |l: &[String]| Value::from(l.to_vec()).to_string();
    Some(match (task, arg) {
        (Task::Gen, _) | (Task::Similarity, _) => return None,
        (Task::Classify, TaskArg::Labels(l)) => format!(
            "Classify the user's text into exactly one of these labels: {}. Answer with the label only.",
            list(l)
        ),
        (Task::Extract, TaskArg::Labels(l)) => format!(
            "Extract these kinds of entities from the user's text: {}. Answer with one JSON object whose keys are exactly these labels and whose values are the extracted text, or null when the text has none.",
            list(l)
        ),
        (Task::Mask, TaskArg::Labels(l)) => format!(
            "Replace every entity of these kinds in the user's text with [MASKED]: {}. Keep everything else exactly as written. Answer with the resulting text only.",
            list(l)
        ),
        (Task::Summarize, TaskArg::MaxWords(n)) if *n > 0 => format!(
            "Summarize the user's text in at most {n} words. Answer with the summary only."
        ),
        (Task::Summarize, _) => {
            "Summarize the user's text concisely. Answer with the summary only.".into()
        }
        (Task::Translate, TaskArg::Language(lang)) => format!(
            "Translate the user's text into the language {}. Answer with the translation only.",
            Value::from(lang.as_str())
        ),
        (Task::Sentiment, _) => "Classify the sentiment of the user's text as positive, negative, neutral or mixed. Answer with that one word.".into(),
        (Task::FixGrammar, _) => "Correct the grammar and spelling of the user's text without changing its meaning or language. Answer with the corrected text only.".into(),
        _ => return None,
    })
}

/// The chat completion body of one row (the model is set by the caller).
pub fn chat_body(task: Task, text: &str, arg: &TaskArg) -> Value {
    let mut messages = Vec::new();
    if let Some(system) = instruction(task, arg) {
        messages.push(json!({ "role": "system", "content": system }));
    }
    messages.push(json!({ "role": "user", "content": text }));
    let mut body = json!({ "messages": messages });
    if task != Task::Gen {
        body["temperature"] = json!(0);
    }
    if task == Task::Extract {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
}

fn bare(answer: &str) -> String {
    answer
        .trim()
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '.')
        .trim()
        .to_string()
}

/// The function's value from the model's answer. Err: the answer is not
/// usable (a row error).
pub fn finish(task: Task, answer: &str, arg: &TaskArg) -> Result<Option<String>, String> {
    match (task, arg) {
        (Task::Classify, TaskArg::Labels(l)) => {
            let a = bare(answer);
            Ok(l.iter().find(|x| x.eq_ignore_ascii_case(&a)).cloned())
        }
        (Task::Sentiment, _) => {
            let a = bare(answer).to_ascii_lowercase();
            let known = ["positive", "negative", "neutral", "mixed"];
            Ok(known.into_iter().find(|k| *k == a).map(str::to_string))
        }
        (Task::Extract, TaskArg::Labels(l)) => extracted(answer, l).map(Some),
        _ => Ok(Some(answer.trim().to_string())),
    }
}

/// The JSON object of ai_extract: exactly the labels, values text or null.
fn extracted(answer: &str, labels: &[String]) -> Result<String, String> {
    let start = answer.find('{');
    let end = answer.rfind('}');
    let parsed = match (start, end) {
        (Some(s), Some(e)) if s < e => serde_json::from_str::<Value>(&answer[s..=e]).ok(),
        _ => None,
    };
    let Some(Value::Object(found)) = parsed else {
        return Err("the model's answer is not a JSON object".into());
    };
    let mut out = serde_json::Map::new();
    for l in labels {
        let v = match found.get(l) {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(s)) => Value::String(s.clone()),
            Some(other) => Value::String(other.to_string()),
        };
        out.insert(l.clone(), v);
    }
    Ok(Value::Object(out).to_string())
}

/// Cosine similarity of two embeddings; None when either is all zeros or
/// their sizes differ.
pub fn cosine(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f64>().sqrt();
    (na > 0.0 && nb > 0.0).then(|| (dot / (na * nb)).clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn resolves_the_default_endpoint_per_task() {
        let mut d = AiDefaults {
            chat_endpoint: Some("chat".into()),
            embedding_endpoint: Some("embed".into()),
            ..Default::default()
        };
        d.task_endpoints
            .insert("ai_translate".into(), "translator".into());
        assert_eq!(d.endpoint_for(Task::Gen), Some("chat"));
        assert_eq!(d.endpoint_for(Task::Similarity), Some("embed"));
        assert_eq!(d.endpoint_for(Task::Translate), Some("translator"));
        assert_eq!(AiDefaults::default().endpoint_for(Task::Gen), None);
    }

    #[test]
    fn parses_labels() {
        assert_eq!(
            labels(&l(&["bug, feature", "bug", " question "]), Task::Classify).unwrap(),
            l(&["bug", "feature", "question"])
        );
        assert!(labels(&l(&["only"]), Task::Classify).is_err());
        assert!(labels(&l(&["person"]), Task::Extract).is_ok());
        assert!(labels(&l(&[""]), Task::Mask).is_err());
    }

    #[test]
    fn builds_instructions() {
        let body = chat_body(
            Task::Classify,
            "it crashes",
            &TaskArg::Labels(l(&["bug", "feature"])),
        );
        assert_eq!(body["messages"][0]["role"], "system");
        assert!(
            body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("[\"bug\",\"feature\"]")
        );
        assert_eq!(body["messages"][1]["content"], "it crashes");
        assert_eq!(body["temperature"], 0);
        let gen_body = chat_body(Task::Gen, "hi", &TaskArg::None);
        assert_eq!(gen_body["messages"].as_array().unwrap().len(), 1);
        let extract = chat_body(Task::Extract, "x", &TaskArg::Labels(l(&["a"])));
        assert_eq!(extract["response_format"]["type"], "json_object");
    }

    #[test]
    fn finishes_answers() {
        let labels = TaskArg::Labels(l(&["bug", "feature"]));
        assert_eq!(
            finish(Task::Classify, " Bug.", &labels),
            Ok(Some("bug".into()))
        );
        assert_eq!(finish(Task::Classify, "other", &labels), Ok(None));
        assert_eq!(
            finish(Task::Sentiment, "Positive", &TaskArg::None),
            Ok(Some("positive".into()))
        );
        let ex = finish(
            Task::Extract,
            "```json\n{\"person\": \"Ada\", \"x\": 1}\n```",
            &TaskArg::Labels(l(&["person", "place"])),
        )
        .unwrap()
        .unwrap();
        assert_eq!(ex, r#"{"person":"Ada","place":null}"#);
        assert!(finish(Task::Extract, "no", &TaskArg::Labels(l(&["a"]))).is_err());
        assert_eq!(
            finish(Task::Gen, " hi ", &TaskArg::None),
            Ok(Some("hi".into()))
        );
    }

    #[test]
    fn cosine_of_embeddings() {
        assert_eq!(cosine(&[1.0, 0.0], &[1.0, 0.0]), Some(1.0));
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), Some(0.0));
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), None);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 2.0]), None);
    }
}
