//! The system catalog's rules (business-spec system_catalog): one read-only
//! catalog per metastore whose tables hold the platform's own records,
//! written only by export jobs running as the reserved principal `system`.
//! The tables themselves and their export live in the metastore.

use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;
use lake_kernel::domain::{DomainError, Principal};

use super::Privilege;

/// Name of the system catalog; reserved.
pub const SYSTEM_CATALOG: &str = "system";
/// business-spec copy.system_catalog_read_only.
pub const READ_ONLY: &str = "PERMISSION_DENIED: the system catalog is read-only.";
/// Comment of the bootstrapped catalog.
pub const CATALOG_COMMENT: &str =
    "The platform's own records (audit log, job runs), read-only; grant SELECT to read them.";
/// system_catalog.grantable: the only privileges granted on the catalog or anything in it.
pub const GRANTABLE: [Privilege; 5] = [
    Privilege::Browse,
    Privilege::UseCatalog,
    Privilege::UseSchema,
    Privilege::Select,
    Privilege::ExternalUseSchema,
];

/// A catalog name nobody may create: `system`, in any case, since SQL
/// engines fold identifiers.
pub fn is_reserved_catalog_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(SYSTEM_CATALOG)
}

/// Whether `catalog` is the system catalog.
pub fn is_system_catalog(catalog: &str) -> bool {
    catalog == SYSTEM_CATALOG
}

/// The internal principal `system`: only an export job's token carries it
/// (development tokens naming it are refused at the edge).
pub fn is_system_caller(p: &Principal) -> bool {
    p.name == SYSTEM_PRINCIPAL && !p.external
}

/// The read-only rule: a create, write, drop, policy, ownership transfer or
/// write credential on the system catalog or anything in it is allowed only
/// to the internal principal `system`, whoever else asks.
pub fn may_write(catalog: &str, caller: &Principal) -> bool {
    !is_system_catalog(catalog) || is_system_caller(caller)
}

/// Only system_catalog.grantable privileges are granted (or revoked) on
/// system securables.
pub fn check_grantable<'a>(
    privileges: impl IntoIterator<Item = &'a Privilege>,
) -> Result<(), DomainError> {
    for p in privileges {
        if !GRANTABLE.contains(p) {
            return Err(DomainError::Invalid(format!(
                "{} cannot be granted on the system catalog; only BROWSE, USE CATALOG, USE SCHEMA, SELECT and EXTERNAL USE SCHEMA can",
                p.name()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lake_kernel::domain::Tenant;

    #[test]
    fn only_the_internal_system_principal_writes_the_system_catalog() {
        let internal = Principal::new(SYSTEM_PRINCIPAL, Tenant::dev(), false);
        let external = Principal::new(SYSTEM_PRINCIPAL, Tenant::dev(), true);
        let admin = Principal::new("admin", Tenant::dev(), false);
        assert!(may_write("system", &internal));
        assert!(!may_write("system", &external));
        assert!(!may_write("system", &admin));
        assert!(may_write("sales", &admin));
        assert!(is_reserved_catalog_name("SYSTEM") && !is_reserved_catalog_name("systems"));
    }

    #[test]
    fn only_grantable_privileges_pass() {
        assert!(check_grantable(&[Privilege::Select, Privilege::UseCatalog]).is_ok());
        assert!(check_grantable(&[Privilege::Modify]).is_err());
        assert!(check_grantable(&[Privilege::AllPrivileges]).is_err());
    }
}
