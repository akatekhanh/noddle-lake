//! Explicit reconcile of the serving engine's access setup (ADR-041
//! default) and the sweep of workspace databases no workspace owns any
//! more (ADR-039 leftovers). Only `lake-clickhouse-reconcile` calls it; the
//! agent never does this at start or as a side effect of a job.

use super::clickhouse::{ClickHouse, ident, literal};
use super::clickhouse_profile::{
    DDL_GRANTS, LOADER_GRANTS, READER_NAME_PATTERN, alter_profile, create_profile, host_clause,
    move_reader, user_grants,
};
use crate::domain::serving_orphans::{OrphanSweep, sweep};
use crate::ports::ServingError;
use crate::ports::purge::ServingPurge;
use std::collections::BTreeSet;
use uuid::Uuid;

/// The serving engine's workspace databases (`ws_<32 hex>`).
const WORKSPACE_DATABASE_PATTERN: &str = "^ws_[0-9a-f]{32}$";

fn names(listing: &str) -> Vec<String> {
    listing
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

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

impl ClickHouse {
    /// Which workspace databases and readers have no workspace in `live`
    /// (every metastore sharing this engine). Reads only.
    pub async fn orphan_sweep(&self, live: &BTreeSet<Uuid>) -> Result<OrphanSweep, ServingError> {
        let databases = self
            .ddl(&format!(
                "SELECT name FROM system.databases WHERE match(name, {}) ORDER BY name",
                literal(WORKSPACE_DATABASE_PATTERN)
            ))
            .await?;
        let readers = self
            .ddl(&format!(
                "SELECT name FROM system.users WHERE match(name, {}) ORDER BY name",
                literal(READER_NAME_PATTERN)
            ))
            .await?;
        Ok(sweep(&names(&databases), &names(&readers), live))
    }

    /// Drop every orphan's reader, database and staging tables (the
    /// workspace purge's own statements, all IF EXISTS); returns how many
    /// workspaces were dropped.
    pub async fn drop_orphans(&self, found: &OrphanSweep) -> Result<usize, ServingError> {
        for orphan in &found.orphans {
            self.drop_workspace(&orphan.names).await?;
        }
        Ok(found.orphans.len())
    }
}
