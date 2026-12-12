//! Listings of foreign catalogs' remote databases (ADR-032). The control
//! plane never connects to a remote database and cannot call the data
//! plane (P-BOUNDARY-01): a stale listing leaves a request there, and this
//! lister claims pending ones through the gateway channel, attaches each
//! database READ_ONLY with the connection's password from this data
//! plane's secret store (or, for a database instance's catalog, a read
//! login it issues), and reports schemas, tables and column types (M1)
//! back. Rows and the password never leave the data plane; a failure is
//! reported with the password removed.

use std::sync::Arc;

use uuid::Uuid;

use super::federation::foreign_attach;
use super::instance_reads::InstanceReads;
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
    /// Read logins on database instances (their catalogs, ADR-032 part 3).
    instances: Option<Arc<InstanceReads>>,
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
            instances: None,
        }
    }

    /// Also list database instances' catalogs, with read logins from `reads`.
    pub fn with_instances(mut self, reads: Option<Arc<InstanceReads>>) -> Self {
        self.instances = reads;
        self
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
        let attach = foreign_attach(
            LISTING_ALIAS,
            &w.connection,
            self.secrets.as_ref(),
            self.instances.as_ref(),
        )
        .await
        .map_err(|e| e.to_string())?;
        tracing::debug!(catalog = %w.catalog_id, egress = %attach.egress, "listing a remote database");
        self.lister.list(attach).await
    }
}
