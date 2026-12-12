//! Phase 11, business-spec platform_operations: what our staff run on the
//! platform beyond tenant records. ADR-034 (billing stack) is open, so this
//! is its default - metering and system.billing.usage, no prices, invoices
//! or payments. Pure: no I/O.

pub mod fleet;
pub mod lifecycle;
pub mod notices;
pub mod purge;
pub mod purge_plan;
pub mod staff;
pub mod support;
pub mod usage;

use lake_kernel::domain::DomainError;

pub(crate) fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// `raw` trimmed, between `min` and `max` characters.
pub(crate) fn bounded_text(
    name: &str,
    raw: &str,
    min: usize,
    max: usize,
) -> Result<String, DomainError> {
    let text = raw.trim();
    let n = text.chars().count();
    if n < min || n > max {
        return Err(invalid(format!(
            "{name} must be {min} to {max} characters (got {n})"
        )));
    }
    Ok(text.to_string())
}
