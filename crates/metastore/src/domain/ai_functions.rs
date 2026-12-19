//! A workspace's AI function defaults (business-spec ai.ai_functions,
//! openapi AiFunctionSettings): which serving endpoint each SQL task
//! function calls. Endpoint names only (M1); a default grants nothing.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use lake_kernel::domain::DomainError;

/// The task functions a workspace sets defaults for (ai_query names its
/// endpoint itself, so it has none).
pub const TASK_FUNCTIONS: [&str; 9] = [
    "ai_gen",
    "ai_classify",
    "ai_extract",
    "ai_summarize",
    "ai_translate",
    "ai_mask",
    "ai_analyze_sentiment",
    "ai_fix_grammar",
    "ai_similarity",
];

/// The one task function that calls an embeddings endpoint.
pub const EMBEDDING_FUNCTION: &str = "ai_similarity";

/// The defaults as a WORKSPACE_ADMIN sets them (updateAiFunctionSettings).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiFunctionDefaults {
    pub chat_endpoint: Option<String>,
    pub embedding_endpoint: Option<String>,
    /// Per-function override, keyed by task function name.
    pub task_endpoints: BTreeMap<String, String>,
}

/// An empty or blank name means no default.
fn named(name: Option<String>) -> Option<String> {
    name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

impl AiFunctionDefaults {
    /// Drop empty names and refuse a key that is not a task function.
    pub fn normalized(self) -> Result<Self, DomainError> {
        let mut tasks = BTreeMap::new();
        for (function, endpoint) in self.task_endpoints {
            if !TASK_FUNCTIONS.contains(&function.as_str()) {
                return Err(DomainError::Invalid(format!(
                    "task_endpoints: {function} is not a task function (one of {})",
                    TASK_FUNCTIONS.join(", ")
                )));
            }
            if let Some(endpoint) = named(Some(endpoint)) {
                tasks.insert(function, endpoint);
            }
        }
        Ok(AiFunctionDefaults {
            chat_endpoint: named(self.chat_endpoint),
            embedding_endpoint: named(self.embedding_endpoint),
            task_endpoints: tasks,
        })
    }

    /// Every endpoint named, once, in name order.
    pub fn endpoint_names(&self) -> BTreeSet<&str> {
        self.chat_endpoint
            .iter()
            .chain(&self.embedding_endpoint)
            .chain(self.task_endpoints.values())
            .map(String::as_str)
            .collect()
    }

    /// The endpoint `function` calls: its override, else the embedding
    /// default (ai_similarity) or the chat default (the others).
    pub fn endpoint_for(&self, function: &str) -> Option<&str> {
        if let Some(e) = self.task_endpoints.get(function) {
            return Some(e);
        }
        if function == EMBEDDING_FUNCTION {
            self.embedding_endpoint.as_deref()
        } else {
            self.chat_endpoint.as_deref()
        }
    }
}

/// The stored defaults of one workspace; no row reads as all unset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiFunctionSettings {
    pub defaults: AiFunctionDefaults,
    pub updated_by: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults(tasks: &[(&str, &str)]) -> AiFunctionDefaults {
        AiFunctionDefaults {
            chat_endpoint: Some("chat".into()),
            embedding_endpoint: Some(" ".into()),
            task_endpoints: tasks
                .iter()
                .map(|(f, e)| (f.to_string(), e.to_string()))
                .collect(),
        }
    }

    #[test]
    fn empty_names_count_as_unset() {
        let d = defaults(&[("ai_translate", ""), ("ai_mask", "masker")])
            .normalized()
            .unwrap();
        assert_eq!(d.embedding_endpoint, None);
        assert_eq!(d.task_endpoints.len(), 1);
        assert_eq!(
            d.endpoint_names().into_iter().collect::<Vec<_>>(),
            ["chat", "masker"]
        );
    }

    #[test]
    fn an_unknown_key_is_refused_by_name() {
        let e = defaults(&[("ai_query", "chat")]).normalized().unwrap_err();
        assert!(e.to_string().contains("ai_query"), "{e}");
    }

    #[test]
    fn a_function_falls_back_to_its_kind_default() {
        let mut d = defaults(&[("ai_translate", "tr")]).normalized().unwrap();
        assert_eq!(d.endpoint_for("ai_translate"), Some("tr"));
        assert_eq!(d.endpoint_for("ai_summarize"), Some("chat"));
        assert_eq!(d.endpoint_for("ai_similarity"), None);
        d.embedding_endpoint = Some("emb".into());
        assert_eq!(d.endpoint_for("ai_similarity"), Some("emb"));
    }
}
