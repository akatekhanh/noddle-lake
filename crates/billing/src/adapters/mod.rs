//! Adapters with no framework underneath: the in-memory store (tests) and
//! the development payment provider. The Postgres store and the Stripe
//! adapter live in crates/metastore.

pub mod fake_provider;
pub mod memory;
