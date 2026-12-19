//! Configuration of the MCP servers' backend (phase 16): where its calls go
//! and the data plane operator's settings, from the environment.

use crate::application::mcp::McpSettings;

/// Where the MCP server's backend calls go, and its settings.
#[derive(Clone, Debug, PartialEq)]
pub struct McpConfig {
    /// The metastore's base URL (createDataToken, listings).
    pub metastore_url: String,
    /// The catalog API base (`.../api/2.1/unity-catalog`).
    pub uc_url: String,
    /// The query gateway (`LAKE_GATEWAY_URL`, default 127.0.0.1:8485).
    pub query_gateway_url: String,
    /// This gateway's own base URL (`LAKE_AI_GATEWAY_URL`, else from the
    /// listen address).
    pub self_url: String,
    pub settings: McpSettings,
}

impl McpConfig {
    /// `LAKE_GATEWAY_URL`, `LAKE_AI_GATEWAY_URL` and
    /// `LAKE_AI_GATEWAY_MCP_{CALLS_PER_MINUTE,MAX_ROWS,REQUIRE_ENDPOINT}`.
    pub fn from_env(
        env: &dyn Fn(&str) -> Option<String>,
        metastore_url: &str,
        uc_url: &str,
        listen: &str,
    ) -> Result<Self, String> {
        let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
        let number = |k: &str, default: u32| -> Result<u32, String> {
            get(k).map_or(Ok(default), |v| {
                v.trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{k} must be a positive integer"))
            })
        };
        let d = McpSettings::default();
        let settings = McpSettings {
            calls_per_minute: number("LAKE_AI_GATEWAY_MCP_CALLS_PER_MINUTE", d.calls_per_minute)?,
            max_rows: number("LAKE_AI_GATEWAY_MCP_MAX_ROWS", d.max_rows)?.min(100_000),
            require_endpoint: get("LAKE_AI_GATEWAY_MCP_REQUIRE_ENDPOINT")
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes")),
        };
        let own = listen
            .replace("0.0.0.0:", "127.0.0.1:")
            .replace("[::]:", "127.0.0.1:");
        Ok(Self {
            metastore_url: metastore_url.trim_end_matches('/').to_string(),
            uc_url: uc_url.trim_end_matches('/').to_string(),
            query_gateway_url: get("LAKE_GATEWAY_URL")
                .unwrap_or_else(|| "http://127.0.0.1:8485".into())
                .trim_end_matches('/')
                .to_string(),
            self_url: get("LAKE_AI_GATEWAY_URL")
                .unwrap_or_else(|| format!("http://{own}"))
                .trim_end_matches('/')
                .to_string(),
            settings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_urls_come_from_the_environment() {
        let env = |k: &str| match k {
            "LAKE_AI_GATEWAY_MCP_MAX_ROWS" => Some("250".to_string()),
            "LAKE_AI_GATEWAY_MCP_REQUIRE_ENDPOINT" => Some("true".to_string()),
            _ => None,
        };
        let c = McpConfig::from_env(
            &env,
            "http://m/",
            "http://m/api/2.1/unity-catalog",
            "0.0.0.0:8487",
        )
        .unwrap();
        assert_eq!(c.settings.max_rows, 250);
        assert!(c.settings.require_endpoint);
        assert_eq!(c.settings.calls_per_minute, 120);
        assert_eq!(c.self_url, "http://127.0.0.1:8487");
        assert_eq!(c.query_gateway_url, "http://127.0.0.1:8485");
        let bad = |k: &str| (k == "LAKE_AI_GATEWAY_MCP_CALLS_PER_MINUTE").then(|| "0".to_string());
        assert!(McpConfig::from_env(&bad, "http://m", "http://m", "x").is_err());
    }
}
