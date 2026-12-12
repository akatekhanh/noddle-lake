//! Money as integer micro-units of a currency.

use super::invalid;
use lake_kernel::domain::DomainError;

/// Micro-units in one unit of a currency.
pub const MICROS_PER_UNIT: i64 = 1_000_000;
/// Micro-units in one cent.
pub const MICROS_PER_CENT: i64 = 10_000;

/// `micros` rounded to whole cents (half away from zero), in cents.
pub fn to_cents(micros: i64) -> i64 {
    let half = MICROS_PER_CENT / 2;
    if micros >= 0 {
        (micros + half) / MICROS_PER_CENT
    } else {
        (micros - half) / MICROS_PER_CENT
    }
}

/// `micros` rounded to whole cents, still in micros.
pub fn round_to_cent(micros: i64) -> i64 {
    to_cents(micros) * MICROS_PER_CENT
}

/// What `quantity` units cost at `unit_price_micros` each, in micros.
pub fn amount(quantity: f64, unit_price_micros: i64) -> i64 {
    // Quantities are small (hours, GB, million tokens) and prices bounded by
    // MAX_UNIT_PRICE, so the product stays far inside i64.
    (quantity * unit_price_micros as f64).round() as i64
}

/// The largest unit price a price book takes: one million units.
pub const MAX_UNIT_PRICE: i64 = 1_000_000 * MICROS_PER_UNIT;

/// A non-negative amount no larger than MAX_UNIT_PRICE.
pub fn checked_price(name: &str, micros: i64) -> Result<i64, DomainError> {
    if !(0..=MAX_UNIT_PRICE).contains(&micros) {
        return Err(invalid(format!(
            "{name} must be between 0 and {MAX_UNIT_PRICE} micros (got {micros})"
        )));
    }
    Ok(micros)
}

/// A lowercase ISO 4217 code (three letters).
pub fn currency(raw: &str) -> Result<String, DomainError> {
    let code = raw.trim().to_ascii_lowercase();
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_lowercase()) {
        return Err(invalid(format!(
            "currency must be a three-letter code (got {raw:?})"
        )));
    }
    Ok(code)
}

/// `micros` as a decimal with two places ("12.34"), for descriptions.
pub fn format(micros: i64) -> String {
    let cents = to_cents(micros);
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.abs();
    format!("{sign}{}.{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_half_away_from_zero_to_cents() {
        assert_eq!(to_cents(5_000), 1);
        assert_eq!(to_cents(4_999), 0);
        assert_eq!(to_cents(-5_000), -1);
        assert_eq!(round_to_cent(1_234_567), 1_230_000);
        assert_eq!(format(1_234_567), "1.23");
        assert_eq!(format(-50_000), "-0.05");
    }

    #[test]
    fn amounts_and_codes() {
        assert_eq!(amount(1.5, 2 * MICROS_PER_UNIT), 3 * MICROS_PER_UNIT);
        assert_eq!(currency(" USD ").unwrap(), "usd");
        assert!(currency("us").is_err());
        assert!(checked_price("p", -1).is_err());
    }
}
