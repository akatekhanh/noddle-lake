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

pub struct ClickHouse {
    http: reqwest::Client,
    config: ClickHouseConfig,
    passwords: ReaderPasswords,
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

    async fn ensure_reader(&self, workspace: &WorkspaceDatabase) -> Result<(), ServingError> {
        let password = self
            .passwords
            .get_or_create(&workspace.reader)
            .map_err(|e| ServingError(format!("reader password store: {e}")))?;
        let mut settings = "readonly = 2".to_string();
        if self.has_setting(ROW_POLICY_SETTING).await? {
            settings.push_str(&format!(", {ROW_POLICY_SETTING} = 1 CONST"));
        }
        let user = ident(&workspace.reader);
        let auth = format!("IDENTIFIED WITH sha256_password BY {}", literal(&password));
        self.exec(
            &format!("CREATE USER IF NOT EXISTS {user} {auth} SETTINGS {settings}"),
            None,
        )
        .await?;
        // The stored password is authoritative, also for a user created earlier.
        self.exec(
            &format!("ALTER USER {user} {auth} SETTINGS {settings}"),
            None,
        )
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
    fn quotes_identifiers_and_literals() {
        assert_eq!(ident("a`b"), "`a\\`b`");
        assert_eq!(literal("{\"k\":\"it's\"}"), "'{\"k\":\"it\\'s\"}'");
    }
}
