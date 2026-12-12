//! ClickHouse over HTTP (ADR-007). Creates the workspace database and its
//! read-only user as the DDL login, and swaps mart snapshots in atomically
//! as the loader login: load into a staging table, then EXCHANGE (or
//! RENAME). Both logins are the bootstrap admin until the split users exist
//! (ADR-041 default; `clickhouse_reconcile.rs`).

use super::clickhouse_profile::{
    READER_PROFILE, ROW_POLICY_SETTING, STAGING_DATABASE, create_profile, host_clause,
    profile_clause, reader_settings,
};
use super::secrets::ReaderPasswords;
use crate::config::{ClickHouseConfig, Login};
use crate::domain::serving::{ServingColumn, WorkspaceDatabase};
use crate::ports::{MartLoad, ServingError, ServingStore};

pub struct ClickHouse {
    http: reqwest::Client,
    pub(super) config: ClickHouseConfig,
    passwords: ReaderPasswords,
    /// Set once the reader profile exists. The agent only creates it on a
    /// fresh server; changing it (and moving existing readers onto it) is
    /// the explicit reconcile's job, never a side effect of a job.
    profile_ready: tokio::sync::OnceCell<()>,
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
            profile_ready: tokio::sync::OnceCell::new(),
        }
    }

    /// Runs one statement as `login` (with an optional body after it);
    /// returns the text.
    pub(super) async fn exec_as(
        &self,
        login: &Login,
        sql: &str,
        body: Option<Vec<u8>>,
    ) -> Result<String, ServingError> {
        let request = self
            .http
            .post(&self.config.url)
            .header("X-ClickHouse-User", &login.user)
            .header("X-ClickHouse-Key", &login.password);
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

    /// DDL and access management.
    pub(super) async fn ddl(&self, sql: &str) -> Result<String, ServingError> {
        self.exec_as(&self.config.ddl, sql, None).await
    }

    /// Mart loads.
    async fn load(&self, sql: &str, body: Option<Vec<u8>>) -> Result<String, ServingError> {
        self.exec_as(&self.config.loader, sql, body).await
    }

    /// The reader profile's settings for this server and the configured limits.
    pub(super) async fn reader_profile_settings(&self) -> Result<String, ServingError> {
        let sql = format!(
            "SELECT count() FROM system.settings WHERE name = {}",
            literal(ROW_POLICY_SETTING)
        );
        let row_policy = self.ddl(&sql).await?.trim() == "1";
        Ok(reader_settings(&self.config.reader_limits, row_policy))
    }

    /// Creates the reader profile when it is missing; warns when an older
    /// one has no limits yet (`lake-clickhouse-reconcile --readers`).
    async fn ensure_profile(&self) -> Result<(), ServingError> {
        let settings = self.reader_profile_settings().await?;
        self.ddl(&create_profile(&settings)).await?;
        let shown = format!("SHOW CREATE SETTINGS PROFILE {}", ident(READER_PROFILE));
        if !self.ddl(&shown).await?.contains("max_memory_usage") {
            tracing::warn!(
                profile = READER_PROFILE,
                "the reader profile has no resource limits; run lake-clickhouse-reconcile --readers"
            );
        }
        Ok(())
    }

    async fn ensure_reader(&self, workspace: &WorkspaceDatabase) -> Result<(), ServingError> {
        self.profile_ready
            .get_or_try_init(|| self.ensure_profile())
            .await?;
        let password = self
            .passwords
            .get_or_create(&workspace.reader)
            .map_err(|e| ServingError(format!("reader password store: {e}")))?;
        let user = ident(&workspace.reader);
        let auth = format!("IDENTIFIED WITH sha256_password BY {}", literal(&password));
        let host = host_clause(&self.config.reader_hosts);
        let profile = profile_clause();
        self.ddl(&format!(
            "CREATE USER IF NOT EXISTS {user} {auth} {host} {profile}"
        ))
        .await?;
        // The stored password is authoritative, also for a user created
        // earlier; the profile replaces any settings it carried inline.
        self.ddl(&format!("ALTER USER {user} {auth} {host} {profile}"))
            .await?;
        let grant = format!("GRANT SELECT ON {}.* TO {user}", ident(&workspace.database));
        self.ddl(&grant).await?;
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
        self.load(&format!("DROP TABLE IF EXISTS {staging}"), None)
            .await?;
        let columns = column_list(&load.columns);
        let create = format!(
            "CREATE TABLE {staging} ({columns}) ENGINE = MergeTree ORDER BY tuple() COMMENT {}",
            literal(&load.comment)
        );
        self.load(&create, None).await?;
        Ok(())
    }

    /// Puts `staging` in place of `target` in one step.
    async fn swap_in(&self, staging: &str, target: &str) -> Result<(), ServingError> {
        let exists = self.load(&format!("EXISTS TABLE {target}"), None).await?;
        if exists.trim() == "1" {
            self.load(&format!("EXCHANGE TABLES {staging} AND {target}"), None)
                .await?;
            self.load(&format!("DROP TABLE {staging}"), None).await?;
        } else {
            self.load(&format!("RENAME TABLE {staging} TO {target}"), None)
                .await?;
        }
        Ok(())
    }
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
            self.ddl(&sql).await?;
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
        self.load(&insert, Some(parquet)).await?;
        let count = self
            .load(&format!("SELECT count() FROM {staging}"), None)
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
    fn quotes_identifiers_and_literals() {
        assert_eq!(ident("a`b"), "`a\\`b`");
        assert_eq!(literal("{\"k\":\"it's\"}"), "'{\"k\":\"it\\'s\"}'");
    }
}
