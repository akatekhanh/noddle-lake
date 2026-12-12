//! The serving engine's side of a workspace purge (ADR-039): the reader
//! goes first so nothing reads while the rest is dropped, then the
//! workspace database, then its leftover staging tables. Every statement
//! is IF EXISTS, so a retried purge converges. The DDL user owns users and
//! workspace databases; only the loader may drop staging tables
//! (clickhouse_profile.rs grants). No quota exists per reader yet (ADR-041
//! default), so there is none to drop.

use super::clickhouse::{ClickHouse, ident, literal};
use super::clickhouse_profile::STAGING_DATABASE;
use crate::domain::serving::WorkspaceDatabase;
use crate::ports::ServingError;
use crate::ports::purge::ServingPurge;

/// The staging-table name prefix of a workspace's mart loads
/// (`<ws_db>__<table>__<job>`).
fn staging_prefix(workspace: &WorkspaceDatabase) -> String {
    format!("{}__", workspace.database)
}

/// The query listing a workspace's staging tables.
fn staging_tables_query(workspace: &WorkspaceDatabase) -> String {
    format!(
        "SELECT name FROM system.tables WHERE database = {} AND startsWith(name, {}) \
         ORDER BY name FORMAT TSVRaw",
        literal(STAGING_DATABASE),
        literal(&staging_prefix(workspace))
    )
}

/// The listed names that really are this workspace's staging tables.
fn staging_names(listing: &str, workspace: &WorkspaceDatabase) -> Vec<String> {
    let prefix = staging_prefix(workspace);
    listing
        .lines()
        .map(str::trim)
        .filter(|name| name.starts_with(&prefix))
        .map(str::to_string)
        .collect()
}

impl ClickHouse {
    /// Drops the workspace's staging tables as the loader; returns how many.
    async fn drop_staging(&self, workspace: &WorkspaceDatabase) -> Result<usize, ServingError> {
        let loader = &self.config.loader;
        let listing = self
            .exec_as(loader, &staging_tables_query(workspace), None)
            .await?;
        let names = staging_names(&listing, workspace);
        for name in &names {
            let table = format!("{}.{}", ident(STAGING_DATABASE), ident(name));
            self.exec_as(loader, &format!("DROP TABLE IF EXISTS {table} SYNC"), None)
                .await?;
        }
        Ok(names.len())
    }
}

#[async_trait::async_trait]
impl ServingPurge for ClickHouse {
    async fn drop_workspace(&self, workspace: &WorkspaceDatabase) -> Result<usize, ServingError> {
        self.ddl(&format!("DROP USER IF EXISTS {}", ident(&workspace.reader)))
            .await?;
        let database = ident(&workspace.database);
        self.ddl(&format!("DROP DATABASE IF EXISTS {database} SYNC"))
            .await?;
        self.drop_staging(workspace).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> WorkspaceDatabase {
        WorkspaceDatabase::for_workspace("00000000-0000-0000-0000-000000000002").unwrap()
    }

    #[test]
    fn staging_tables_are_found_by_the_workspace_prefix() {
        let ws = workspace();
        assert_eq!(
            staging_tables_query(&ws),
            "SELECT name FROM system.tables WHERE database = 'lake_staging' AND \
             startsWith(name, 'ws_00000000000000000000000000000002__') ORDER BY name FORMAT TSVRaw"
        );
        let listing = format!(
            "{db}__sales__j1\n{db}__x__j2\nws_other__t__j\n\n",
            db = ws.database
        );
        assert_eq!(
            staging_names(&listing, &ws),
            vec![
                format!("{}__sales__j1", ws.database),
                format!("{}__x__j2", ws.database)
            ]
        );
    }
}
