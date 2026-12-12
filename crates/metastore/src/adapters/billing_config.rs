//! The billing stack's settings and payment provider, from the environment
//! (P-SECRET-01: names only, values never in code or logs).
//!
//! - LAKE_PAYMENT_PROVIDER: `fake` (default) or `stripe`.
//! - fake: LAKE_FAKE_PROVIDER_SETTLE (`always` default, `with_method`,
//!   `never`) and LAKE_FAKE_WEBHOOK_SECRET (webhooks refused without it).
//! - stripe: STRIPE_SECRET_KEY and STRIPE_WEBHOOK_SECRET. Refused with
//!   LAKE_DEV_AUTH=1: development and tests never call Stripe.
//! - LAKE_BILLING_REVIEW_DAYS (3), LAKE_BILLING_TERMS_DAYS (14),
//!   LAKE_BILLING_CLOSE_LAG_HOURS (3), LAKE_BILLING_TRIAL_DAYS (30),
//!   LAKE_BILLING_TRIAL_CREDIT (whole currency units, 100),
//!   LAKE_BILLING_CURRENCY (usd), LAKE_CONSOLE_URL (the web console).

use std::sync::Arc;

use anyhow::{Context, Result, bail};

use super::payments::stripe::{StripeKeys, StripeProvider};
use crate::application::platform::billing::BillingOps;
use lake_billing::adapters::fake_provider::{FakeProvider, FakeSettlement};
use lake_billing::application::{BillingPorts, BillingSettings};
use lake_billing::domain::money::MICROS_PER_UNIT;
use lake_billing::ports::{BillingStore, PaymentProvider};

/// An environment lookup (std::env::var in production, a map in tests).
pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn set(env: Env, key: &str) -> Option<String> {
    env(key).filter(|v| !v.trim().is_empty())
}

fn number(env: Env, key: &str, default: i64, range: (i64, i64)) -> Result<i64> {
    let value = match set(env, key) {
        Some(v) => v
            .trim()
            .parse::<i64>()
            .with_context(|| format!("{key} must be a whole number"))?,
        None => default,
    };
    if value < range.0 || value > range.1 {
        bail!("{key} must be between {} and {}", range.0, range.1);
    }
    Ok(value)
}

/// The billing settings.
pub fn settings(env: Env) -> Result<BillingSettings> {
    let d = BillingSettings::default();
    let currency = set(env, "LAKE_BILLING_CURRENCY").unwrap_or(d.default_currency);
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_lowercase()) {
        bail!("LAKE_BILLING_CURRENCY must be three lowercase letters (an ISO 4217 code)");
    }
    Ok(BillingSettings {
        review_days: number(env, "LAKE_BILLING_REVIEW_DAYS", d.review_days, (0, 30))?,
        payment_terms_days: number(
            env,
            "LAKE_BILLING_TERMS_DAYS",
            d.payment_terms_days,
            (0, 90),
        )?,
        close_lag_hours: number(
            env,
            "LAKE_BILLING_CLOSE_LAG_HOURS",
            d.close_lag_hours,
            (0, 72),
        )?,
        trial_days: number(env, "LAKE_BILLING_TRIAL_DAYS", d.trial_days, (1, 365))?,
        trial_credit_micros: number(
            env,
            "LAKE_BILLING_TRIAL_CREDIT",
            d.trial_credit_micros / MICROS_PER_UNIT,
            (0, 1_000_000),
        )? * MICROS_PER_UNIT,
        default_currency: currency,
        console_url: set(env, "LAKE_CONSOLE_URL")
            .unwrap_or(d.console_url)
            .trim_end_matches('/')
            .to_string(),
    })
}

/// The payment provider LAKE_PAYMENT_PROVIDER names.
pub fn provider(env: Env, dev_auth: bool, terms_days: i64) -> Result<Arc<dyn PaymentProvider>> {
    match set(env, "LAKE_PAYMENT_PROVIDER")
        .as_deref()
        .unwrap_or("fake")
    {
        "fake" => {
            let raw = set(env, "LAKE_FAKE_PROVIDER_SETTLE").unwrap_or_else(|| "always".into());
            let settlement = FakeSettlement::parse(&raw)
                .context("LAKE_FAKE_PROVIDER_SETTLE must be always, with_method or never")?;
            let secret = set(env, "LAKE_FAKE_WEBHOOK_SECRET");
            Ok(Arc::new(FakeProvider::new(settlement, secret)))
        }
        "stripe" => {
            if dev_auth {
                bail!(
                    "LAKE_PAYMENT_PROVIDER=stripe is refused with LAKE_DEV_AUTH=1: development never calls Stripe"
                );
            }
            let keys = StripeKeys {
                secret_key: set(env, "STRIPE_SECRET_KEY")
                    .context("STRIPE_SECRET_KEY is required")?,
                webhook_secret: set(env, "STRIPE_WEBHOOK_SECRET")
                    .context("STRIPE_WEBHOOK_SECRET is required")?,
            };
            Ok(Arc::new(StripeProvider::new(keys, terms_days)?))
        }
        other => bail!("LAKE_PAYMENT_PROVIDER must be fake or stripe, got {other:?}"),
    }
}

/// The billing ports over `store`, configured from `env`.
pub fn billing_ports(
    store: Arc<dyn BillingStore>,
    env: Env,
    dev_auth: bool,
) -> Result<BillingPorts> {
    let settings = settings(env)?;
    let provider = provider(env, dev_auth, settings.payment_terms_days)?;
    Ok(BillingPorts {
        store,
        provider,
        settings,
    })
}

/// Every `every_secs` on the platform plane: one billing pass (rating,
/// cycle close, finalization, provider push, dunning, budgets). With
/// `seed_dev` (LAKE_DEV_AUTH=1) the placeholder price books are written
/// first when there are none (domain::seed; never real prices).
pub fn spawn(ops: BillingOps, every_secs: u64, seed_dev: bool) {
    if every_secs == 0 {
        return;
    }
    tokio::spawn(async move {
        if seed_dev {
            match ops.engine().prices.seed_dev().await {
                Ok(0) => {}
                Ok(n) => tracing::info!(versions = n, "dev placeholder price books seeded"),
                Err(e) => tracing::warn!(error = %e, "dev price book seed failed"),
            }
        }
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(every_secs));
        loop {
            ticker.tick().await;
            let s = ops.cycle().await;
            if s.rated + (s.drafted + s.finalized + s.suspended + s.budget_alerts) as u64 > 0 {
                tracing::info!(
                    rated = s.rated,
                    drafted = s.drafted,
                    finalized = s.finalized,
                    pushed = s.pushed,
                    suspended = s.suspended,
                    alerts = s.budget_alerts,
                    "billing pass"
                );
            }
            for e in &s.errors {
                tracing::warn!(error = %e, "billing pass step failed");
            }
        }
    });
}

/// std::env as an Env.
pub fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn the_fake_provider_is_the_default_and_stripe_is_refused_in_dev() {
        let none = env_of(&[]);
        assert_eq!(provider(&none, true, 14).unwrap().name(), "fake");
        let stripe = env_of(&[
            ("LAKE_PAYMENT_PROVIDER", "stripe"),
            ("STRIPE_SECRET_KEY", "test-secret-key"),
            ("STRIPE_WEBHOOK_SECRET", "test-webhook-secret"),
        ]);
        assert!(provider(&stripe, true, 14).is_err());
        assert_eq!(provider(&stripe, false, 14).unwrap().name(), "stripe");
        let missing = env_of(&[("LAKE_PAYMENT_PROVIDER", "stripe")]);
        assert!(provider(&missing, false, 14).is_err());
    }

    #[test]
    fn settings_have_defaults_and_bounds() {
        let s = settings(&env_of(&[("LAKE_BILLING_TRIAL_CREDIT", "25")])).unwrap();
        assert_eq!((s.review_days, s.trial_credit_micros), (3, 25_000_000));
        assert!(settings(&env_of(&[("LAKE_BILLING_TERMS_DAYS", "900")])).is_err());
        assert!(settings(&env_of(&[("LAKE_BILLING_CURRENCY", "USD")])).is_err());
    }
}
