//! The account purge's adapters (ADR-039), built the same way by the
//! metastore process and by `lake-purge`: records as lake_purger, the run
//! journal as lake_platform, OpenFGA, the managed bucket through the
//! service identity when the process has one, and the workspace purge seam
//! (closed here; the metastore process opens it with workspace_purge jobs,
//! `PurgeService::of_core`).

use std::sync::Arc;

use sqlx::PgPool;

use super::openfga::OpenFgaPurge;
use super::postgres::{PgPurgeJournal, PgTenantRecords, open_purger};
use super::s3::{S3Client, S3Credentials, S3Purge};
use super::workspace_purge::NoWorkspacePurgeLink;
use crate::application::platform::purge::PurgePorts;
use crate::config::S3Config;
use crate::ports::purge::StoragePurge;

/// What the purge's adapters are built from (no secrets in Debug).
pub struct PurgeWiring<'a> {
    pub openfga_url: &'a str,
    /// The service identity (saas, byoc); None in a hybrid process.
    pub s3: Option<&'a S3Config>,
    /// A pool running as lake_platform.
    pub platform: PgPool,
}

/// The purge's ports, or None when no lake_purger login is configured
/// (LAKE_DATABASE_URL_PURGER, or the LAKE_DATABASE_URL fallback).
pub async fn purge_ports(w: PurgeWiring<'_>) -> anyhow::Result<Option<PurgePorts>> {
    let Some(pool) = open_purger().await? else {
        tracing::warn!(
            "account purge off: no lake_purger login (LAKE_DATABASE_URL_PURGER; dev/db-roles.sh)"
        );
        return Ok(None);
    };
    let storage: Option<Arc<dyn StoragePurge>> = match w.s3 {
        Some(s3) => {
            let client = S3Client::new(
                &s3.endpoint,
                &s3.region,
                S3Credentials {
                    access_key: s3.access_key.clone(),
                    secret_key: s3.secret_key.clone(),
                    session_token: None,
                },
            )?;
            Some(Arc::new(S3Purge::new(client, &s3.bucket)))
        }
        None => None,
    };
    Ok(Some(PurgePorts {
        records: Arc::new(PgTenantRecords::new(pool)),
        journal: Arc::new(PgPurgeJournal::new(w.platform)),
        authz: Arc::new(OpenFgaPurge::new(w.openfga_url)?),
        storage,
        workspaces: Arc::new(NoWorkspacePurgeLink),
    }))
}
