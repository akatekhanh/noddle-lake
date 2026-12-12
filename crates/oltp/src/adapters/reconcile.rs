//! Reconciler: brings databases made before provision-time hardening (or
//! changed by hand) to the same state as a fresh `provision` (`harden`).
//!
//! It runs only when an operator asks (`lake-oltp-reconcile`); nothing calls
//! it at startup. Without `apply` it changes nothing and reports what each
//! database lacks. A database the admin login cannot take over (still owned
//! by the bootstrap superuser) fails on its own; dev/oltp-roles.sh hands such
//! databases over first.

use super::harden::{STATE_QUERY, gaps, state_of};
use super::pg_error;
use super::static_server::StaticServer;
use crate::domain::DatabaseRoles;
use crate::ports::OltpError;

/// Instance databases: `db_<instance id>`.
pub const DATABASE_PATTERN: &str = "db\\_%";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileOptions {
    /// Change the databases; false only reports.
    pub apply: bool,
    /// Harden every database, also those whose catalog state looks done
    /// (re-runs the in-database steps).
    pub all: bool,
    /// One database instead of every `db_*`.
    pub only: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing missing at the cluster level; left alone.
    Hardened,
    /// Would be hardened (report only).
    Pending,
    /// Hardened now.
    Fixed,
    /// Stopped instance: the cluster-level steps ran, the in-database steps
    /// wait for a run after it starts again.
    FixedWhileStopped,
    /// Failed; the message names the step and SQLSTATE only.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseReport {
    pub database: String,
    /// What it lacked before this run.
    pub gaps: Vec<String>,
    pub outcome: Outcome,
}

impl StaticServer {
    /// Reconcile the instance databases; one database's failure does not
    /// stop the others.
    pub async fn reconcile(
        &self,
        options: &ReconcileOptions,
    ) -> Result<Vec<DatabaseReport>, OltpError> {
        let pattern = match &options.only {
            Some(name) => name.replace('_', "\\_"),
            None => DATABASE_PATTERN.to_string(),
        };
        let mut admin = self.admin().await?;
        let rows: Vec<_> = sqlx::query_as(STATE_QUERY)
            .bind(pattern)
            .fetch_all(&mut admin)
            .await
            .map_err(pg_error("list the databases"))?;
        let mut reports = Vec::with_capacity(rows.len());
        for row in rows {
            let state = state_of(row);
            let roles = match DatabaseRoles::of(&state.database) {
                Ok(roles) => roles,
                Err(e) => {
                    reports.push(DatabaseReport {
                        database: state.database,
                        gaps: vec![],
                        outcome: Outcome::Failed(e.to_string()),
                    });
                    continue;
                }
            };
            let missing = gaps(&state, &roles, &self.config.limits);
            let outcome = if missing.is_empty() && !options.all {
                Outcome::Hardened
            } else if !options.apply {
                Outcome::Pending
            } else {
                match self.harden(&mut admin, &state.database, &roles).await {
                    Ok(()) if state.allow_connections => Outcome::Fixed,
                    Ok(()) => Outcome::FixedWhileStopped,
                    Err(e) => Outcome::Failed(e.to_string()),
                }
            };
            reports.push(DatabaseReport {
                database: state.database,
                gaps: missing,
                outcome,
            });
        }
        Ok(reports)
    }
}
