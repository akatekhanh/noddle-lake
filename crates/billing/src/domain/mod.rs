//! Billing rules (business-spec platform_operations.pricing and billing).
//! Pure: no I/O, no async. Amounts are integer micro-units of the price
//! book's currency (1 = 0.000001), so rating never loses a fraction of a
//! cent; invoice lines are rounded to whole cents.

pub mod alerts;
pub mod budgets;
pub mod caps;
pub mod credits;
pub mod dunning;
pub mod invoices;
pub mod list_prices;
pub mod meters;
pub mod money;
pub mod plans;
pub mod price_book;
pub mod profile;
pub mod rating;
pub mod seed;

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
