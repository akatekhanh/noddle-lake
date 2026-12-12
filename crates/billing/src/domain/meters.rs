//! The meters a price book may price (business-spec
//! platform_operations.metering.meters), and which of them each
//! deployment mode bills (platform_operations.pricing.modes).

use super::invalid;
use lake_kernel::domain::DomainError;

/// (meter id, unit) of every meter. crates/metastore keeps its ledger's
/// meter list equal to this one (a unit test there).
pub const METERS: [(&str, &str); 10] = [
    ("compute", "NU"),
    ("sql_warehouse", "NU"),
    ("serving", "NU"),
    ("oltp", "NU"),
    ("streaming_ingest", "GB"),
    ("ai_tokens", "1M tokens"),
    ("serving_endpoint", "NU"),
    ("vector_search", "NU"),
    ("managed_storage", "GB-month"),
    ("egress", "GB"),
];

/// The unit of `meter`, or INVALID when it is not a meter.
pub fn unit_of(meter: &str) -> Result<&'static str, DomainError> {
    METERS
        .iter()
        .find(|(id, _)| *id == meter)
        .map(|(_, unit)| *unit)
        .ok_or_else(|| invalid(format!("{meter:?} is not a meter")))
}

/// Where the planes run (business-spec offerings).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    Saas,
    Hybrid,
    Byoc,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Saas, Mode::Hybrid, Mode::Byoc];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Saas => "saas",
            Mode::Hybrid => "hybrid",
            Mode::Byoc => "byoc",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Mode::ALL
            .into_iter()
            .find(|m| m.as_str() == raw.trim())
            .ok_or_else(|| invalid(format!("mode must be saas, hybrid or byoc (got {raw:?})")))
    }

    /// Whether this mode bills a meter of `unit`: saas bills every meter;
    /// hybrid and byoc bill platform NU only - the customer pays its own
    /// cloud for storage and egress (AC-BILL-02).
    pub fn bills(self, unit: &str) -> bool {
        self == Mode::Saas || unit == "NU"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_and_byoc_bill_only_nu() {
        assert!(Mode::Saas.bills("GB-month"));
        assert!(!Mode::Hybrid.bills("GB"));
        assert!(!Mode::Byoc.bills("1M tokens"));
        assert!(Mode::Byoc.bills("NU"));
        assert_eq!(unit_of("egress").unwrap(), "GB");
        assert!(unit_of("cpu").is_err());
    }
}
