//! Foreign catalogs on the UC listing routes (ADR-032): before listSchemas
//! or listTables reads a foreign catalog's cached listing, a stale one is
//! asked for again; a catalog never listed yet waits briefly for the data
//! plane's first listing, so the first call already answers with it.
//! Failures here are left to the listing call, which makes the real checks.

use std::time::Duration;

use lake_catalog::domain::foreign::Freshness;
use lake_kernel::domain::Principal;

use super::super::AppState;

/// Longest a call waits for a catalog's first listing.
const FIRST_LISTING_WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(250);

/// Ask for a fresh listing of `catalog` when it is foreign and stale.
pub async fn ensure_listed(s: &AppState, p: &Principal, op: &'static str, catalog: &str) {
    let catalogs = &s.services.catalogs;
    let pending_first = match catalogs.refresh_foreign(p, op, catalog).await {
        Ok(Some(Freshness::Pending { listed_before })) => !listed_before,
        Ok(_) => false,
        Err(e) => {
            tracing::debug!(%catalog, "foreign listing refresh skipped: {e}");
            false
        }
    };
    if !pending_first {
        return;
    }
    let started = tokio::time::Instant::now();
    while started.elapsed() < FIRST_LISTING_WAIT {
        tokio::time::sleep(POLL).await;
        if catalogs.foreign_listed(p, catalog).await.unwrap_or(true) {
            return;
        }
    }
}
