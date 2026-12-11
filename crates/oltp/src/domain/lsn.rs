//! Postgres log sequence numbers: 64-bit WAL positions written `X/Y` (two
//! hex halves), the form `pg_lsn` reads and prints.

use std::fmt;

use super::DomainError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lsn(pub u64);

impl Lsn {
    /// Before every change: what a feed that never applied anything has committed.
    pub const ZERO: Lsn = Lsn(0);

    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let bad = || DomainError::Invalid(format!("not an LSN: {text:?}"));
        let (high, low) = text.trim().split_once('/').ok_or_else(bad)?;
        let high = u32::from_str_radix(high, 16).map_err(|_| bad())?;
        let low = u32::from_str_radix(low, 16).map_err(|_| bad())?;
        Ok(Lsn((u64::from(high) << 32) | u64::from(low)))
    }
}

impl fmt::Display for Lsn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:X}/{:X}", self.0 >> 32, self.0 & 0xFFFF_FFFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_orders() {
        let a = Lsn::parse("0/16B3748").unwrap();
        assert_eq!(a.0, 0x16B_3748);
        assert_eq!(a.to_string(), "0/16B3748");
        let b = Lsn::parse("1/0").unwrap();
        assert!(b > a && a > Lsn::ZERO);
        assert_eq!(Lsn::ZERO.to_string(), "0/0");
        for bad in ["", "16B3748", "x/1", "1/2/3"] {
            assert!(Lsn::parse(bad).is_err(), "{bad}");
        }
    }
}
