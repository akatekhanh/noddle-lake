//! Catalog isolation and workspace bindings (business-spec workspace_binding).

use lake_kernel::domain::DomainError;
use uuid::Uuid;

/// business-spec workspace_binding.isolation_modes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsolationMode {
    Open,
    Isolated,
}

impl IsolationMode {
    /// UC spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            IsolationMode::Open => "OPEN",
            IsolationMode::Isolated => "ISOLATED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "OPEN" => Ok(IsolationMode::Open),
            "ISOLATED" => Ok(IsolationMode::Isolated),
            _ => Err(DomainError::Invalid(format!(
                "unknown isolation_mode {raw:?} (OPEN or ISOLATED)"
            ))),
        }
    }
}

/// business-spec workspace_binding.binding_types
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingType {
    ReadWrite,
    ReadOnly,
}

impl BindingType {
    /// Wire spelling (Databricks bindings API).
    pub fn as_str(self) -> &'static str {
        match self {
            BindingType::ReadWrite => "BINDING_TYPE_READ_WRITE",
            BindingType::ReadOnly => "BINDING_TYPE_READ_ONLY",
        }
    }

    /// Accepts `read_write`, `READ_WRITE` and `BINDING_TYPE_READ_WRITE` (same for read_only).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let norm = raw.trim().to_ascii_uppercase();
        match norm.strip_prefix("BINDING_TYPE_").unwrap_or(&norm) {
            "READ_WRITE" => Ok(BindingType::ReadWrite),
            "READ_ONLY" => Ok(BindingType::ReadOnly),
            _ => Err(DomainError::Invalid(format!(
                "unknown binding_type {raw:?} (read_write or read_only)"
            ))),
        }
    }

    /// The catalog relation a binding writes.
    pub fn relation(self) -> &'static str {
        match self {
            BindingType::ReadWrite => "bound_rw",
            BindingType::ReadOnly => "bound_ro",
        }
    }
}

/// One workspace a catalog is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogBinding {
    pub workspace_id: Uuid,
    pub binding_type: BindingType,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_types_accept_every_spelling() {
        for raw in ["read_only", "READ_ONLY", "BINDING_TYPE_READ_ONLY"] {
            assert_eq!(BindingType::parse(raw).unwrap(), BindingType::ReadOnly);
        }
        assert!(BindingType::parse("write").is_err());
        assert_eq!(
            IsolationMode::parse("isolated").unwrap(),
            IsolationMode::Isolated
        );
    }
}
