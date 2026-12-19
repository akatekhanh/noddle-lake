//! Adapters of the OltpProvider interface. Only `static_server` exists: one
//! Postgres server reached with one admin login (the dev stand-in for
//! CloudNativePG, rollout.phase_3 scope_cuts). `harden` is the per-database
//! isolation every provision applies; `reconcile` applies it to existing
//! databases on an operator's request (ADR-037 default); `lookup` reads
//! online tables for feature serving with the read-only role (phase 17).

mod admin;
mod dump;
mod harden;
pub mod lookup;
pub mod reconcile;
mod session;
pub mod static_server;

pub use harden::DatabaseState;
pub use lookup::{FoundRow, OnlineReader};
pub use reconcile::{DatabaseReport, Outcome, ReconcileOptions};
pub use static_server::{DatabaseLimits, ServerConfig, StaticServer};

use crate::ports::OltpError;

/// SQLSTATE classes worth a retry: connection (08), transaction rollback
/// (40), resources (53), operator intervention (57), object in use (55), and
/// a database that does not exist yet (3D000, provisioning still queued).
fn retryable(code: &str) -> bool {
    ["08", "40", "53", "55", "57"]
        .iter()
        .any(|class| code.starts_with(class))
        || code == "3D000"
}

/// Map a driver error to an OltpError naming the step and the SQLSTATE only:
/// Postgres messages can quote row values.
pub(crate) fn pg_error(step: &'static str) -> impl Fn(sqlx::Error) -> OltpError {
    move |e| match &e {
        sqlx::Error::Database(db) => {
            let code = db.code().map(|c| c.to_string()).unwrap_or_default();
            let text = format!("{step}: SQLSTATE {code}");
            if retryable(&code) {
                OltpError::Unavailable(text)
            } else {
                OltpError::Refused(text)
            }
        }
        _ => OltpError::Unavailable(format!("{step}: {}", kind(&e))),
    }
}

/// A short, value-free name for a non-database driver error.
fn kind(e: &sqlx::Error) -> &'static str {
    match e {
        sqlx::Error::Io(_) => "connection failed",
        sqlx::Error::Tls(_) => "TLS failed",
        sqlx::Error::PoolTimedOut => "timed out",
        sqlx::Error::Protocol(_) => "protocol error",
        _ => "driver error",
    }
}

/// The SQLSTATE of a database error, if it is one.
pub(crate) fn sqlstate(e: &sqlx::Error) -> Option<String> {
    match e {
        sqlx::Error::Database(db) => db.code().map(|c| c.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_classes() {
        for code in ["08006", "40001", "55006", "57P01", "3D000"] {
            assert!(retryable(code), "{code}");
        }
        for code in ["22P02", "42P01", "23505", ""] {
            assert!(!retryable(code), "{code}");
        }
    }
}
