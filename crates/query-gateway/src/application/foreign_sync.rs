//! Listings of foreign catalogs' remote databases (ADR-032). The control
//! plane never connects to a remote database and cannot call the data
//! plane (P-BOUNDARY-01): a stale listing leaves a request there, and this
//! lister claims pending ones through the gateway channel, attaches each
//! database READ_ONLY with the connection's password from this data
//! plane's secret store, and reports schemas, tables and column types (M1)
//! back. Rows and the password never leave the data plane; a failure is
//! reported with the password removed.

use std::sync::Arc;

use lake_worker::federation::ForeignAttach;
use uuid::Uuid;

use super::federation::PASSWORD_OPTION;
use crate::domain::secrets::Namespace;
use crate::ports::foreign::{ListingChannel, ListingWork, RemoteLister};
use crate::ports::secrets::SecretStore;
use crate::ports::warehouse::ControlError;

/// The engine alias a listing attaches the remote database as.
const LISTING_ALIAS: &str = "lake_listing";

pub struct ForeignLister {
    channel: Arc<dyn ListingChannel>,
    lister: Arc<dyn RemoteLister>,
    /// None when this data plane stores no secrets.
    secrets: Option<Arc<dyn SecretStore>>,
    /// The only account served, when pinned.
    account: Option<Uuid>,
}

impl ForeignLister {
    pub fn new(
        channel: Arc<dyn ListingChannel>,
        lister: Arc<dyn RemoteLister>,
        secrets: Option<Arc<dyn SecretStore>>,
        account: Option<Uuid>,
    ) -> Self {
        Self {
            channel,
            lister,
            secrets,
            account,
        }
    }

    /// Run every pending listing once; returns how many were reported.
    pub async fn run_once(&self) -> Result<usize, ControlError> {
        let work = self.channel.claim_listings(self.account).await?;
        let mut reported = 0;
        for w in work {
            let result = self.list(&w).await;
            if let Err(e) = &result {
                tracing::info!(catalog = %w.catalog_id, "foreign catalog listing failed: {e}");
            }
            self.channel.report_listing(&w, result).await?;
            reported += 1;
        }
        Ok(reported)
    }

    async fn list(
        &self,
        w: &ListingWork,
    ) -> Result<Vec<crate::ports::foreign::ListedSchema>, String> {
        let c = &w.connection;
        let password = match &self.secrets {
            Some(store) => store
                .get(&Namespace::Connection(c.connection_id), PASSWORD_OPTION)
                .await
                .map_err(|e| e.to_string())?,
            None => None,
        };
        let attach = ForeignAttach::new(
            LISTING_ALIAS,
            &c.connection_type,
            &c.options,
            &c.database,
            password,
        )
        .map_err(|e| e.to_string())?;
        tracing::debug!(catalog = %w.catalog_id, egress = %attach.egress, "listing a remote database");
        self.lister.list(attach).await
    }
}
