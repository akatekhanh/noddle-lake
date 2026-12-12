//! Stripe webhook verification: the `Stripe-Signature` header is
//! `t=<unix seconds>,v1=<hex HMAC-SHA256 of "<t>.<payload>">[,v1=...]`
//! under the endpoint's signing secret. A signature older or newer than
//! the tolerance is refused (replays of old events); event ids are
//! deduplicated by the billing service.

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

use lake_billing::ports::ProviderEvent;
use lake_kernel::application::{AppError, AppResult};

type HmacSha256 = Hmac<Sha256>;

/// Seconds a signature stays acceptable (Stripe's own default).
pub(super) const TOLERANCE_SECS: i64 = 300;

fn refused(msg: &str) -> AppError {
    AppError::Unauthenticated(format!("UNAUTHENTICATED: {msg}"))
}

/// Check `header` against `payload` under `secret` at `now`.
pub(super) fn verify(
    secret: &str,
    payload: &[u8],
    header: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut stamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => stamp = v.parse::<i64>().ok(),
            Some(("v1", v)) => signatures.extend(hex::decode(v).ok()),
            _ => {}
        }
    }
    let stamp = stamp.ok_or_else(|| refused("the webhook signature has no timestamp"))?;
    if (now.timestamp() - stamp).abs() > TOLERANCE_SECS {
        return Err(refused("the webhook signature is outside the tolerance"));
    }
    for signature in signatures {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
            .map_err(|_| AppError::internal("the webhook secret is not usable"))?;
        mac.update(stamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(payload);
        if mac.verify_slice(&signature).is_ok() {
            return Ok(());
        }
    }
    Err(refused("the webhook signature does not verify"))
}

fn object_text<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event
        .pointer("/data/object")
        .and_then(|o| o.get(key))
        .and_then(Value::as_str)
}

/// Read a verified event: the ones billing acts on, the rest Ignored.
pub(super) fn event(payload: &[u8]) -> AppResult<ProviderEvent> {
    let event: Value = serde_json::from_slice(payload)
        .map_err(|_| AppError::invalid("INVALID_PARAMETER_VALUE: the event is not JSON"))?;
    let text = |k: &str| {
        event
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let (event_id, kind) = (text("id"), text("type"));
    if event_id.is_empty() {
        return Err(AppError::invalid(
            "INVALID_PARAMETER_VALUE: the event has no id",
        ));
    }
    let id = object_text(&event, "id").map(str::to_string);
    Ok(match (kind.as_str(), id) {
        ("invoice.paid", Some(provider_invoice_id)) => ProviderEvent::InvoicePaid {
            event_id,
            provider_invoice_id,
        },
        ("invoice.payment_failed", Some(provider_invoice_id)) => ProviderEvent::PaymentFailed {
            event_id,
            provider_invoice_id,
        },
        ("checkout.session.completed", _) if object_text(&event, "mode") == Some("setup") => {
            match object_text(&event, "customer") {
                Some(customer) => ProviderEvent::PaymentMethodAttached {
                    event_id,
                    customer_ref: customer.to_string(),
                    summary: "payment method on file (Stripe)".into(),
                },
                None => ProviderEvent::Ignored { event_id, kind },
            }
        }
        _ => ProviderEvent::Ignored { event_id, kind },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, stamp: i64, payload: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{stamp}.").as_bytes());
        mac.update(payload);
        format!("t={stamp},v1={}", hex::encode(mac.finalize().into_bytes()))
    }

    #[test]
    fn a_signed_event_verifies_and_anything_else_is_refused() {
        let now: DateTime<Utc> = "2026-12-01T00:00:00Z".parse().unwrap();
        let body = br#"{"id":"evt_1","type":"invoice.paid","data":{"object":{"id":"in_1"}}}"#;
        let header = sign("test-webhook-secret", now.timestamp(), body);
        verify("test-webhook-secret", body, &header, now).unwrap();
        assert!(verify("other", body, &header, now).is_err());
        assert!(verify("test-webhook-secret", b"{}", &header, now).is_err());
        let late = now + chrono::Duration::seconds(TOLERANCE_SECS + 1);
        assert!(verify("test-webhook-secret", body, &header, late).is_err());
        assert!(verify("test-webhook-secret", body, "v1=00", now).is_err());
        assert_eq!(
            event(body).unwrap(),
            ProviderEvent::InvoicePaid {
                event_id: "evt_1".into(),
                provider_invoice_id: "in_1".into()
            }
        );
    }

    #[test]
    fn a_setup_checkout_attaches_a_method_and_other_events_are_ignored() {
        let setup = br#"{"id":"evt_2","type":"checkout.session.completed","data":{"object":{"mode":"setup","customer":"cus_1"}}}"#;
        assert!(matches!(
            event(setup).unwrap(),
            ProviderEvent::PaymentMethodAttached { .. }
        ));
        let other = br#"{"id":"evt_3","type":"customer.updated","data":{"object":{}}}"#;
        assert_eq!(event(other).unwrap().kind(), "customer.updated");
    }
}
