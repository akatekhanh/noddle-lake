//! PaymentProvider adapters beyond crates/billing's dev FakeProvider:
//! Stripe (ADR-034). Chosen by adapters::billing_config; never built in
//! dev (LAKE_DEV_AUTH=1) or in tests, which use the FakeProvider.

pub mod stripe;
mod stripe_webhook;
