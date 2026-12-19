//! Pure rules of operational Postgres: names, roles, LSNs, types, the
//! pgoutput decoder, the change-feed planner and (phase 17) online lookups.
//! No I/O, no async.

pub mod changes;
pub mod lookup;
pub mod lsn;
pub mod names;
pub mod pgoutput;
pub mod roles;
pub mod types;

pub use changes::{FeedBatch, RowChange, plan};
pub use lsn::Lsn;
pub use names::{PgTable, check_ident, quote_ident, quote_literal};
pub use roles::{DatabaseRoles, check_duration};
pub use types::{PgColumn, postgres_type};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("{0}")]
    Invalid(String),
}
