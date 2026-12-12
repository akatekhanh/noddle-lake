//! An account's billing profile: its customer at the payment provider,
//! whether a payment method is on file (a provider-side summary, never a
//! card number), a BILLING_ADMIN's dunning hold, and why billing suspended
//! it, if it did.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::dunning::SuspendReason;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BillingProfile {
    pub account_id: Uuid,
    /// The provider holding the customer (fake, stripe).
    pub provider: Option<String>,
    pub customer_ref: Option<String>,
    /// What the provider says about the method on file ("card ending 0000").
    pub payment_method: Option<String>,
    pub payment_method_at: Option<DateTime<Utc>>,
    pub dunning_hold_until: Option<DateTime<Utc>>,
    pub dunning_hold_reason: Option<String>,
    pub suspended_for: Option<SuspendReason>,
    pub updated_at: DateTime<Utc>,
}

impl BillingProfile {
    /// A profile with nothing on it yet.
    pub fn empty(account_id: Uuid, now: DateTime<Utc>) -> Self {
        BillingProfile {
            account_id,
            provider: None,
            customer_ref: None,
            payment_method: None,
            payment_method_at: None,
            dunning_hold_until: None,
            dunning_hold_reason: None,
            suspended_for: None,
            updated_at: now,
        }
    }

    /// The customer at `provider`, if one was created there.
    pub fn customer_at(&self, provider: &str) -> Option<&str> {
        self.customer_ref
            .as_deref()
            .filter(|_| self.provider.as_deref() == Some(provider))
    }
}
