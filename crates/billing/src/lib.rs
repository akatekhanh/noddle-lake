//! The platform plane's billing context (ADR-034, business-spec
//! platform_operations pricing and billing): versioned price books, the
//! rating job, plans, commitments and credits, monthly invoices with credit
//! notes, budgets, dunning, and the PaymentProvider port behind which money
//! moves (Stripe or the dev FakeProvider).
//!
//! The ledger and rating are ours; money is not. Domain, ports and
//! application only, plus two adapters with no framework underneath (the
//! in-memory store and the FakeProvider). The Postgres store, the HTTP
//! routes and the Stripe adapter live in crates/metastore, which also
//! enforces the staff and account checks before calling in here.

pub mod adapters;
pub mod application;
pub mod domain;
pub mod ports;

// Application tests run on the in-memory adapters, so they sit outside the
// pure layers (P-LAYER-01).
#[cfg(test)]
mod tests;
