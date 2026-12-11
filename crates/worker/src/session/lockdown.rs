//! R-08 lockdown policy as data: an ordered list of DuckDB settings and the
//! phase each one is applied in. Pure; the session builder executes it.
//!
//! DuckDB's settings are not a sandbox (ADR-020 is); they narrow what SQL in
//! the job can do to the process it runs in.

use crate::sql::literal;

/// When a setting is applied relative to loading extensions and ATTACH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Before any extension loads or secret exists.
    Early,
    /// After the catalog is attached: anything that would block the attach
    /// itself (network, configuration changes) goes here.
    AfterAttach,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Text(String),
    List(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub name: &'static str,
    pub value: Value,
    pub phase: Phase,
    /// A required setting that fails aborts the job; an optional one is
    /// reported and skipped (some are startup-only in some DuckDB builds).
    pub required: bool,
    pub why: &'static str,
}

impl Setting {
    pub fn sql(&self) -> String {
        let v = match &self.value {
            Value::Bool(b) => b.to_string(),
            Value::Text(t) => literal(t),
            Value::List(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|i| literal(i))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        format!("SET {} = {v}", self.name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LockdownPolicy {
    settings: Vec<Setting>,
}

const LOCK_CONFIGURATION: &str = "lock_configuration";
pub const ENABLE_EXTERNAL_ACCESS: &str = "enable_external_access";
pub const ALLOWED_DIRECTORIES: &str = "allowed_directories";

/// A boolean setting applied before extensions load: (name, required, why).
type EarlyFlag = (&'static str, bool, &'static str);

/// Every early setting is `false`; a refused optional one is reported.
const EARLY: &[EarlyFlag] = &[
    (
        "allow_persistent_secrets",
        true,
        "secrets never touch disk unencrypted (R-08)",
    ),
    ("allow_community_extensions", true, "only core extensions"),
    (
        "allow_unsigned_extensions",
        false,
        "signed extensions only (startup-only in some builds)",
    ),
    (
        "autoinstall_known_extensions",
        true,
        "no downloads triggered by job SQL",
    ),
    (
        "autoload_known_extensions",
        true,
        "only the extensions the worker loads",
    ),
];

impl Setting {
    fn early(flag: &EarlyFlag) -> Self {
        let (name, required, why) = *flag;
        Self {
            name,
            value: Value::Bool(false),
            phase: Phase::Early,
            required,
            why,
        }
    }

    fn after_attach(name: &'static str, value: Value, why: &'static str) -> Self {
        Self {
            name,
            value,
            phase: Phase::AfterAttach,
            required: true,
            why,
        }
    }
}

impl LockdownPolicy {
    /// The phase-1 policy. Order matters: `lock_configuration` is last.
    ///
    /// `allowed` are the URL prefixes that stay reachable once
    /// enable_external_access is off. Measured on DuckDB 2.0.1: with external
    /// access off, both the Iceberg REST calls and the s3:// data files are
    /// refused unless their prefixes are in allowed_directories.
    pub fn strict(allowed: Vec<String>) -> Self {
        let mut settings: Vec<Setting> = EARLY.iter().map(Setting::early).collect();
        settings.push(Setting::after_attach(
            ALLOWED_DIRECTORIES,
            Value::List(allowed),
            "the catalog endpoint and storage stay reachable (R-08)",
        ));
        settings.push(Setting::after_attach(
            ENABLE_EXTERNAL_ACCESS,
            Value::Bool(false),
            "no local files, no ad-hoc URLs; the attached catalog keeps working",
        ));
        settings.push(Setting::after_attach(
            LOCK_CONFIGURATION,
            Value::Bool(true),
            "job SQL cannot undo any of the above",
        ));
        Self { settings }
    }

    /// The same policy without one setting (diagnostics, e.g. measuring R-08).
    pub fn without(mut self, name: &str) -> Self {
        assert_ne!(
            name, LOCK_CONFIGURATION,
            "lock_configuration is never optional"
        );
        self.settings.retain(|s| s.name != name);
        self
    }

    pub fn settings(&self, phase: Phase) -> impl Iterator<Item = &Setting> {
        self.settings.iter().filter(move |s| s.phase == phase)
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.settings.iter().map(|s| s.name).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Vec<String> {
        vec!["http://m/iceberg/".into(), "s3://".into()]
    }

    #[test]
    fn strict_policy_disables_persistent_secrets_first_and_locks_last() {
        let p = LockdownPolicy::strict(allowed());
        let names = p.names();
        assert_eq!(names.first(), Some(&"allow_persistent_secrets"));
        assert_eq!(names.last(), Some(&LOCK_CONFIGURATION));
        let after: Vec<_> = p.settings(Phase::AfterAttach).map(|s| s.name).collect();
        assert_eq!(
            after,
            vec![
                ALLOWED_DIRECTORIES,
                ENABLE_EXTERNAL_ACCESS,
                LOCK_CONFIGURATION
            ]
        );
        let dirs = p.settings(Phase::AfterAttach).next().unwrap().sql();
        assert_eq!(
            dirs,
            "SET allowed_directories = ['http://m/iceberg/', 's3://']"
        );
    }

    #[test]
    fn renders_set_statements() {
        let p = LockdownPolicy::strict(allowed());
        let early: Vec<String> = p.settings(Phase::Early).map(Setting::sql).collect();
        assert_eq!(early[0], "SET allow_persistent_secrets = false");
        let text = Setting {
            name: "x",
            value: Value::Text("a'b".into()),
            phase: Phase::Early,
            required: true,
            why: "",
        };
        assert_eq!(text.sql(), "SET x = 'a''b'");
    }

    #[test]
    fn without_removes_one_setting() {
        let p = LockdownPolicy::strict(allowed()).without(ENABLE_EXTERNAL_ACCESS);
        assert!(!p.names().contains(&ENABLE_EXTERNAL_ACCESS));
        assert!(p.names().contains(&LOCK_CONFIGURATION));
    }

    #[test]
    #[should_panic]
    fn lock_configuration_cannot_be_removed() {
        let _ = LockdownPolicy::strict(allowed()).without(LOCK_CONFIGURATION);
    }
}
