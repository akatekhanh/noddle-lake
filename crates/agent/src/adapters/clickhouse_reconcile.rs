//! Explicit reconcile of the serving engine's access setup (ADR-041
//! default). Only `lake-clickhouse-reconcile` calls it; the agent never does
//! this at start or as a side effect of a job.

use super::clickhouse::{ClickHouse, ident, literal};
use super::clickhouse_profile::{
    DDL_GRANTS, LOADER_GRANTS, READER_NAME_PATTERN, alter_profile, create_profile, host_clause,
    move_reader, user_grants,
};
use crate::ports::ServingError;

impl ClickHouse {
    /// Creates or updates the split DDL and loader users as the bootstrap
    /// admin: sha256 password in SQL-managed storage, the agent's host list,
    /// and exactly their grants. Returns the users it set up (none when
    /// neither is configured apart from the admin).
    pub async fn reconcile_users(&self) -> Result<Vec<String>, ServingError> {
        let split = self.config.split_users();
        if split.is_empty() {
            return Ok(Vec::new());
        }
        let admin = self.config.admin.as_ref().ok_or_else(|| {
            ServingError("LAKE_CLICKHOUSE_PASSWORD (the admin) is needed to create users".into())
        })?;
        let host = host_clause(&self.config.agent_hosts);
        let mut done = Vec::new();
        for login in split {
            let grants: &[&str] = if *login == self.config.ddl {
                &DDL_GRANTS
            } else {
                &LOADER_GRANTS
            };
            let user = ident(&login.user);
            let auth = format!(
                "IDENTIFIED WITH sha256_password BY {}",
                literal(&login.password)
            );
            let create = format!("CREATE USER IF NOT EXISTS {user} {auth} {host}");
            self.exec_as(admin, &create, None).await?;
            let alter = format!("ALTER USER {user} {auth} {host}");
            self.exec_as(admin, &alter, None).await?;
            for statement in user_grants(&login.user, grants) {
                self.exec_as(admin, &statement, None).await?;
            }
            done.push(login.user.clone());
        }
        Ok(done)
    }

    /// Puts the reader profile on the configured limits, then every existing
    /// workspace reader on that profile and the reader host list (passwords
    /// and grants are kept). Returns how many readers it moved.
    pub async fn reconcile_readers(&self) -> Result<usize, ServingError> {
        let settings = self.reader_profile_settings().await?;
        self.ddl(&create_profile(&settings)).await?;
        self.ddl(&alter_profile(&settings)).await?;
        let list = format!(
            "SELECT name FROM system.users WHERE match(name, {}) ORDER BY name",
            literal(READER_NAME_PATTERN)
        );
        let readers = self.ddl(&list).await?;
        let mut moved = 0;
        for user in readers.lines().map(str::trim).filter(|u| !u.is_empty()) {
            self.ddl(&move_reader(user, &self.config.reader_hosts))
                .await?;
            moved += 1;
        }
        Ok(moved)
    }
}
