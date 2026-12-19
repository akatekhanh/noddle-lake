//! Errors of AI functions. Every message reads `CODE: function: detail`
//! (business-spec errors), so the engine's error text carries the code and
//! names the function; `public` finds it again in an engine message.

/// The business-spec error codes an AI function can end with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    PermissionDenied,
    NotFound,
    Invalid,
    FailedPrecondition,
    ResourceExhausted,
    Unavailable,
    Unauthenticated,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::NotFound => "NOT_FOUND",
            Self::Invalid => "INVALID_PARAMETER_VALUE",
            Self::FailedPrecondition => "FAILED_PRECONDITION",
            Self::ResourceExhausted => "RESOURCE_EXHAUSTED",
            Self::Unavailable => "TEMPORARILY_UNAVAILABLE",
            Self::Unauthenticated => "UNAUTHENTICATED",
        }
    }

    /// The code of an AI gateway `error_code`, else of its HTTP status.
    pub fn of_gateway(error_code: &str, status: u16) -> Self {
        match error_code {
            "PERMISSION_DENIED" => Self::PermissionDenied,
            "NOT_FOUND" => Self::NotFound,
            "INVALID_PARAMETER_VALUE" => Self::Invalid,
            "FAILED_PRECONDITION" => Self::FailedPrecondition,
            "RESOURCE_EXHAUSTED" => Self::ResourceExhausted,
            "UNAUTHENTICATED" => Self::Unauthenticated,
            "TEMPORARILY_UNAVAILABLE" => Self::Unavailable,
            _ => match status {
                401 => Self::Unauthenticated,
                403 => Self::PermissionDenied,
                404 => Self::NotFound,
                400 | 422 => Self::Invalid,
                429 => Self::ResourceExhausted,
                _ => Self::Unavailable,
            },
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [
            Self::PermissionDenied,
            Self::NotFound,
            Self::Invalid,
            Self::FailedPrecondition,
            Self::ResourceExhausted,
            Self::Unavailable,
            Self::Unauthenticated,
        ]
        .into_iter()
        .find(|c| c.as_str() == word)
    }
}

/// One AI function failure. `detail` never holds a token or an internal URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiError {
    pub code: Code,
    /// The SQL function (`ai_query`, `vector_search`...).
    pub function: String,
    pub detail: String,
    /// The gateway's Retry-After on RESOURCE_EXHAUSTED.
    pub retry_after: Option<std::time::Duration>,
}

impl AiError {
    pub fn new(code: Code, function: &str, detail: impl Into<String>) -> Self {
        Self {
            code,
            function: function.to_string(),
            detail: detail.into(),
            retry_after: None,
        }
    }

    pub fn invalid(function: &str, detail: impl Into<String>) -> Self {
        Self::new(Code::Invalid, function, detail)
    }

    /// The same failure reported by another function.
    pub fn in_function(mut self, function: &str) -> Self {
        function.clone_into(&mut self.function);
        self
    }

    /// A retry can get past it (rate limit, outage).
    pub fn is_transient(&self) -> bool {
        matches!(self.code, Code::ResourceExhausted | Code::Unavailable)
    }
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {}: {}",
            self.code.as_str(),
            self.function,
            self.detail
        )
    }
}

impl std::error::Error for AiError {}

/// The AI function failure inside an engine message (DuckDB prefixes its
/// own error class), as `(code, message)`; None when the message is not one.
pub fn public(engine_message: &str) -> Option<(&'static str, String)> {
    let mut from = 0;
    while let Some(at) = engine_message[from..].find(": ") {
        let colon = from + at;
        let start = engine_message[..colon]
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_uppercase() || *c == '_'))
            .map_or(0, |(i, c)| i + c.len_utf8());
        let word = &engine_message[start..colon];
        let rest = &engine_message[colon + 2..];
        if let Some(code) = Code::parse(word)
            && is_function_prefix(rest)
        {
            let message = engine_message[start..].trim_end().to_string();
            return Some((code.as_str(), message));
        }
        from = colon + 2;
    }
    None
}

/// `rest` starts with `ai_<name>: ` or `vector_search: `.
fn is_function_prefix(rest: &str) -> bool {
    let Some((name, _)) = rest.split_once(": ") else {
        return false;
    };
    (name.starts_with("ai_") || name == "vector_search")
        && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_code_function_and_detail() {
        let e = AiError::new(
            Code::PermissionDenied,
            "ai_query",
            "serving endpoint \"chat\": you do not have CAN_QUERY on it.",
        );
        assert_eq!(
            e.to_string(),
            "PERMISSION_DENIED: ai_query: serving endpoint \"chat\": you do not have CAN_QUERY on it."
        );
    }

    #[test]
    fn finds_the_failure_in_an_engine_message() {
        let m = "Invalid Input Error: PERMISSION_DENIED: ai_classify: serving endpoint \"x\": no.";
        assert_eq!(
            public(m),
            Some((
                "PERMISSION_DENIED",
                "PERMISSION_DENIED: ai_classify: serving endpoint \"x\": no.".to_string()
            ))
        );
        assert_eq!(
            public("HTTP 403: PERMISSION_DENIED: you do not have SELECT"),
            None
        );
        assert_eq!(public("Binder Error: column x not found"), None);
        assert!(public("x INVALID_PARAMETER_VALUE: vector_search: bad").is_some());
        assert!(public("é NOT_FOUND: ai_gen: x").is_some());
    }

    #[test]
    fn maps_gateway_codes_and_statuses() {
        assert_eq!(
            Code::of_gateway("PERMISSION_DENIED", 403),
            Code::PermissionDenied
        );
        assert_eq!(Code::of_gateway("", 429), Code::ResourceExhausted);
        assert_eq!(Code::of_gateway("", 502), Code::Unavailable);
        assert!(AiError::new(Code::Unavailable, "ai_gen", "x").is_transient());
    }
}
