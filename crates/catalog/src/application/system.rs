//! The system catalog's read-only rule as every mutation path applies it
//! (business-spec system_catalog.rules), in the catalog and in the other
//! contexts that write into catalog tables.

use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::Principal;

use crate::domain::system::{self, READ_ONLY};

/// Refuse any change on the system catalog or anything in it unless the
/// caller is the internal principal `system`.
pub fn ensure_writable(catalog: &str, p: &Principal) -> AppResult<()> {
    if system::may_write(catalog, p) {
        Ok(())
    } else {
        Err(AppError::PermissionDenied(READ_ONLY.into()))
    }
}
