//! The ordered statements that turn a fresh DuckDB into a locked-down,
//! attached session. Pure: the builder executes it step by step.

use super::lockdown::{LockdownPolicy, Phase};
use crate::catalog::AttachSpec;
use crate::sql::literal;

/// Extensions the worker loads explicitly (autoload is off). Pre-staged and
/// signed in production (ADR-006); INSTALL is a no-op when already present.
pub const EXTENSIONS: &[&str] = &["parquet", "avro", "httpfs", "iceberg"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// Spill directory for blocking operators (ADR-006); also the only local
    /// path DuckDB keeps allowed once external access is off.
    TempDir,
    Lockdown {
        required: bool,
    },
    ExtensionDir,
    Extension,
    Secret,
    Attach,
}

#[derive(Clone, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    pub label: String,
    pub sql: String,
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Secret statements carry the token; never print them.
        let sql = if self.kind == StepKind::Secret {
            "<redacted>"
        } else {
            &self.sql
        };
        write!(f, "{:?} {} {}", self.kind, self.label, sql)
    }
}

/// Local paths the session uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paths {
    pub extension_dir: Option<String>,
    pub temp_dir: Option<String>,
}

pub fn plan(policy: &LockdownPolicy, spec: &AttachSpec, paths: &Paths) -> Vec<Step> {
    let lockdown = |phase| {
        policy.settings(phase).map(|s| Step {
            kind: StepKind::Lockdown {
                required: s.required,
            },
            label: s.name.to_string(),
            sql: s.sql(),
        })
    };
    let mut steps: Vec<Step> = vec![];
    if let Some(dir) = &paths.temp_dir {
        steps.push(Step {
            kind: StepKind::TempDir,
            label: "temp_directory".into(),
            sql: format!("SET temp_directory = {}", literal(dir)),
        });
    }
    steps.extend(lockdown(Phase::Early));
    if let Some(dir) = &paths.extension_dir {
        steps.push(Step {
            kind: StepKind::ExtensionDir,
            label: "extension_directory".into(),
            sql: format!("SET extension_directory = {}", literal(dir)),
        });
    }
    for ext in EXTENSIONS {
        for verb in ["INSTALL", "LOAD"] {
            steps.push(Step {
                kind: StepKind::Extension,
                label: format!("{verb} {ext}"),
                sql: format!("{verb} {ext}"),
            });
        }
    }
    steps.push(Step {
        kind: StepKind::Secret,
        label: spec.secret_name.clone(),
        sql: spec.secret_sql(),
    });
    steps.push(Step {
        kind: StepKind::Attach,
        label: spec.alias.clone(),
        sql: spec.attach_sql(),
    });
    steps.extend(lockdown(Phase::AfterAttach));
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps() -> Vec<Step> {
        plan(
            &LockdownPolicy::strict(vec![]),
            &AttachSpec::new("http://m/iceberg", "c", "lake", "zz-token-zz"),
            &Paths::default(),
        )
    }

    fn pos(steps: &[Step], label: &str) -> usize {
        steps
            .iter()
            .position(|s| s.label == label)
            .unwrap_or_else(|| panic!("no step {label}"))
    }

    #[test]
    fn order_is_lockdown_extensions_secret_attach_lock() {
        let s = steps();
        assert!(pos(&s, "allow_persistent_secrets") < pos(&s, "INSTALL parquet"));
        assert!(pos(&s, "autoload_known_extensions") < pos(&s, "LOAD iceberg"));
        assert!(pos(&s, "LOAD iceberg") < pos(&s, "lake_catalog_token"));
        assert!(pos(&s, "lake_catalog_token") < pos(&s, "lake"));
        assert!(pos(&s, "lake") < pos(&s, "enable_external_access"));
        assert_eq!(s.last().unwrap().label, "lock_configuration");
    }

    #[test]
    fn exactly_one_secret_and_it_is_the_catalog_token() {
        let s = steps();
        let secrets: Vec<_> = s
            .iter()
            .filter(|x| x.sql.contains("SECRET (") || x.kind == StepKind::Secret)
            .collect();
        assert_eq!(secrets.len(), 1, "R-02: no client-side storage secret");
        assert!(secrets[0].sql.contains("TYPE ICEBERG"));
        assert!(!format!("{:?}", secrets[0]).contains("zz-token-zz"));
    }

    #[test]
    fn local_paths_come_first() {
        let paths = Paths {
            extension_dir: Some("/ext".into()),
            temp_dir: Some("/spill".into()),
        };
        let s = plan(
            &LockdownPolicy::strict(vec![]),
            &AttachSpec::new("http://m", "c", "lake", "t"),
            &paths,
        );
        assert_eq!(s[0].sql, "SET temp_directory = '/spill'");
        assert!(pos(&s, "extension_directory") < pos(&s, "INSTALL parquet"));
    }
}
