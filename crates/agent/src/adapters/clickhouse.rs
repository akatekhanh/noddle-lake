//! ClickHouse over HTTP as the data plane's admin user (ADR-007). Creates the
//! workspace database and its read-only user, and swaps mart snapshots in
//! atomically: load into a staging table, then EXCHANGE (or RENAME).

use super::secrets::ReaderPasswords;
use crate::config::ClickHouseConfig;
use crate::domain::serving::{ServingColumn, WorkspaceDatabase};
use crate::ports::{MartLoad, ServingError, ServingStore};

/// Staging tables live outside every workspace database, so a reader never
/// sees a half-loaded mart.
const STAGING_DATABASE: &str = "lake_staging";
/// Deny rows when no row policy matches (only in versions that have it).
const ROW_POLICY_SETTING: &str = "throw_on_unmatched_row_policies";
/// The settings profile of every workspace reader user.
const READER_PROFILE: &str = "lake_serving_reader";
/// Read-only, and the optimisations that would run a caller's predicate
/// below a policy rewrite's row filter (on rows it hides, leaking them
/// through an error or a delay) pinned off with CONST constraints, so a
/// reader can never turn them back on (R-04). The query gateway sends the
/// same values with every query (its BARRIER_SETTINGS).
const READER_SETTINGS: &str = "readonly = 2, \
    enable_optimize_predicate_expression = 0 CONST, \
    query_plan_filter_push_down = 0 CONST, \
    optimize_move_to_prewhere = 0 CONST, \
    short_circuit_function_evaluation = 'force_enable' CONST";
/// Names of workspace reader users (`ws_<uuid simple>_ro`).
const READER_NAME_PATTERN: &str = "^ws_[0-9a-f]{32}_ro$";

pub struct ClickHouse {
    http: reqwest::Client,
    config: ClickHouseConfig,
    passwords: ReaderPasswords,
    /// Set once the profile is current and every existing reader uses it.
    readers_migrated: tokio::sync::OnceCell<()>,
}

/// A backtick-quoted identifier.
pub fn ident(name: &str) -> String {
    format!("`{}`", name.replace('\\', "\\\\").replace('`', "\\`"))
}

/// A single-quoted string literal.
pub fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

impl ClickHouse {
    pub fn new(
        http: reqwest::Client,
        config: ClickHouseConfig,
        passwords: ReaderPasswords,
    ) -> Self {
        Self {
            http,
            config,
            passwords,
            readers_migrated: tokio::sync::OnceCell::new(),
        }
    }

    /// Runs one statement (with an optional body after it); returns the text.
    async fn exec(&self, sql: &str, body: Option<Vec<u8>>) -> Result<String, ServingError> {
        let request = self
            .http
            .post(&self.config.url)
            .header("X-ClickHouse-User", &self.config.user)
            .header("X-ClickHouse-Key", &self.config.password);
        let request = match body {
            Some(bytes) => request.query(&[("query", sql)]).body(bytes),
            None => request.body(sql.to_string()),
        };
        let response = request
            .send()
            .await
            .map_err(|e| ServingError(format!("unreachable: {e}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let first_line = text.lines().next().unwrap_or_default();
            return Err(ServingError(format!("{status}: {first_line}")));
        }
        Ok(text)
    }

    async fn has_setting(&self, name: &str) -> Result<bool, ServingError> {
        let sql = format!(
            "SELECT count() FROM system.settings WHERE name = {}",
            literal(name)
        );
        Ok(self.exec(&sql, None).await?.trim() == "1")
    }

    /// Creates or updates the reader profile, then puts every reader user
    /// that already exists on it (users created before the profile existed
    /// carried their settings inline). Idempotent; runs once per process.
    async fn migrate_readers(&self) -> Result<(), ServingError> {
        let mut settings = READER_SETTINGS.to_string();
        if self.has_setting(ROW_POLICY_SETTING).await? {
            settings.push_str(&format!(", {ROW_POLICY_SETTING} = 1 CONST"));
        }
        let profile = ident(READER_PROFILE);
        self.exec(
            &format!("CREATE SETTINGS PROFILE IF NOT EXISTS {profile} SETTINGS {settings}"),
            None,
        )
        .await?;
        // ALTER keeps the profile's id, so users that name it stay on it.
        self.exec(
            &format!("ALTER SETTINGS PROFILE {profile} SETTINGS {settings}"),
            None,
        )
        .await?;
        let list = format!(
            "SELECT name FROM system.users WHERE match(name, {}) ORDER BY name",
            literal(READER_NAME_PATTERN)
        );
        for user in self.exec(&list, None).await?.lines() {
            let alter = format!("ALTER USER {} {}", ident(user.trim()), profile_clause());
            self.exec(&alter, None).await?;
        }
        tracing::info!(
            profile = READER_PROFILE,
            "workspace reader users are on the barrier profile"
        );
        Ok(())
    }

    async fn ensure_reader(&self, workspace: &WorkspaceDatabase) -> Result<(), ServingError> {
        self.readers_migrated
            .get_or_try_init(|| self.migrate_readers())
            .await?;
        let password = self
            .passwords
            .get_or_create(&workspace.reader)
            .map_err(|e| ServingError(format!("reader password store: {e}")))?;
        let user = ident(&workspace.reader);
        let auth = format!("IDENTIFIED WITH sha256_password BY {}", literal(&password));
        let profile = profile_clause();
        self.exec(
            &format!("CREATE USER IF NOT EXISTS {user} {auth} {profile}"),
            None,
        )
        .await?;
        // The stored password is authoritative, also for a user created
        // earlier; the profile replaces any settings it carried inline.
        self.exec(&format!("ALTER USER {user} {auth} {profile}"), None)
            .await?;
        let grant = format!("GRANT SELECT ON {}.* TO {user}", ident(&workspace.database));
        self.exec(&grant, None).await?;
        Ok(())
    }

    fn staging_name(load: &MartLoad) -> String {
        let job: String = load
            .job_id
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        format!(
            "{}.{}",
            ident(STAGING_DATABASE),
            ident(&format!(
                "{}__{}__{job}",
                load.workspace.database, load.table
            ))
        )
    }

    async fn create_staging(&self, staging: &str, load: &MartLoad) -> Result<(), ServingError> {
        self.exec(&format!("DROP TABLE IF EXISTS {staging}"), None)
            .await?;
        let columns = column_list(&load.columns);
        let create = format!(
            "CREATE TABLE {staging} ({columns}) ENGINE = MergeTree ORDER BY tuple() COMMENT {}",
            literal(&load.comment)
        );
        self.exec(&create, None).await?;
        Ok(())
    }

    /// Puts `staging` in place of `target` in one step.
    async fn swap_in(&self, staging: &str, target: &str) -> Result<(), ServingError> {
        let exists = self.exec(&format!("EXISTS TABLE {target}"), None).await?;
        if exists.trim() == "1" {
            self.exec(&format!("EXCHANGE TABLES {staging} AND {target}"), None)
                .await?;
            self.exec(&format!("DROP TABLE {staging}"), None).await?;
        } else {
            self.exec(&format!("RENAME TABLE {staging} TO {target}"), None)
                .await?;
        }
        Ok(())
    }
}

/// A reader user's whole settings list: the barrier profile only.
fn profile_clause() -> String {
    format!("SETTINGS PROFILE {}", literal(READER_PROFILE))
}

fn column_list(columns: &[ServingColumn]) -> String {
    let mut parts = Vec::with_capacity(columns.len());
    for column in columns {
        parts.push(format!(
            "{} {}",
            ident(&column.name),
            column.clickhouse_type
        ));
    }
    parts.join(", ")
}

#[async_trait::async_trait]
impl ServingStore for ClickHouse {
    async fn ensure_workspace(&self, workspace: &WorkspaceDatabase) -> Result<(), ServingError> {
        for database in [STAGING_DATABASE, workspace.database.as_str()] {
            let sql = format!("CREATE DATABASE IF NOT EXISTS {}", ident(database));
            self.exec(&sql, None).await?;
        }
        self.ensure_reader(workspace).await
    }

    async fn replace_mart(&self, load: &MartLoad) -> Result<u64, ServingError> {
        let staging = Self::staging_name(load);
        self.create_staging(&staging, load).await?;
        let parquet = tokio::fs::read(&load.parquet_path)
            .await
            .map_err(|e| ServingError(format!("read export: {e}")))?;
        let insert = format!("INSERT INTO {staging} FORMAT Parquet");
        self.exec(&insert, Some(parquet)).await?;
        let count = self
            .exec(&format!("SELECT count() FROM {staging}"), None)
            .await?;
        let target = format!("{}.{}", ident(&load.workspace.database), ident(&load.table));
        self.swap_in(&staging, &target).await?;
        count
            .trim()
            .parse()
            .map_err(|_| ServingError(format!("unexpected row count {count:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_profile_pins_every_barrier_setting_as_const() {
        for name in [
            "enable_optimize_predicate_expression = 0 CONST",
            "query_plan_filter_push_down = 0 CONST",
            "optimize_move_to_prewhere = 0 CONST",
            "short_circuit_function_evaluation = 'force_enable' CONST",
            "readonly = 2",
        ] {
            assert!(READER_SETTINGS.contains(name), "{name}");
        }
        assert_eq!(profile_clause(), "SETTINGS PROFILE 'lake_serving_reader'");
    }

    #[test]
    fn quotes_identifiers_and_literals() {
        assert_eq!(ident("a`b"), "`a\\`b`");
        assert_eq!(literal("{\"k\":\"it's\"}"), "'{\"k\":\"it\\'s\"}'");
    }
}
