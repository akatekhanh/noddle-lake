//! Change feeds: inserts, updates and deletes of a Postgres table with a
//! primary key applied to a lake table (business-spec oltp, AC-OLTP-02).
//! Every run acts as the feed's creator.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    MAX_OLTP_ITEMS, OltpService, instance_by_id, instance_by_name, parse_id, queue, queue_cleanup,
};
use crate::domain::oltp::pg_table;
use crate::domain::{ChangeFeed, CleanupTarget, DatabaseInstance, JobKind};
use crate::ports::UnitOfWork;
use lake_catalog::application::resolve;
use lake_catalog::domain::TableFullName;
use lake_kernel::application::PageRequest;
use lake_kernel::application::paging::PageCursor;
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::{AuthzKind, Principal};

#[derive(Clone, Debug)]
pub struct CreateChangeFeed {
    /// Database instance name.
    pub instance: String,
    /// Postgres schema.table with a primary key (bare name: public).
    pub source_table: String,
    /// catalog.schema.table of an existing lake table with the same columns.
    pub target_table: String,
}

/// What one run of the feed does (agent.proto ChangeFeed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FeedRun {
    /// Apply changes; `backfill` first copies the source's existing rows.
    Apply { backfill: bool },
    /// Drop the slot and the publication (the feed was deleted).
    Drop,
}

impl FeedRun {
    /// A run before any run succeeded still backfills, so a refresh queued
    /// ahead of the first run cannot skip the copy (the agent copies once
    /// per slot, whichever run comes first).
    pub(super) fn for_refresh(f: &ChangeFeed) -> Self {
        FeedRun::Apply {
            backfill: f.applied_lsn.is_none(),
        }
    }
}

pub(super) fn feed_payload(
    f: &ChangeFeed,
    i: &DatabaseInstance,
    catalog: &str,
    run: FeedRun,
) -> Value {
    json!({
        "drop": run == FeedRun::Drop,
        "backfill": run == FeedRun::Apply { backfill: true },
        "change_feed_id": f.id.to_string(),
        "catalog": catalog,
        "database": i.database(),
        "source_table": f.source_table,
        "target_table": f.target_table,
        "slot_name": f.slot_name(),
    })
}

fn catalog_of(full_name: &str) -> &str {
    full_name.split('.').next().unwrap_or_default()
}

async fn load(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<ChangeFeed> {
    let uuid = parse_id(id, Missing::ChangeFeed)?;
    uow.oltp()
        .feed(uuid)
        .await?
        .ok_or_else(|| AppError::not_found(Missing::ChangeFeed, id))
}

impl OltpService {
    /// Record the feed and queue its first run. Needs CAN_MANAGE on the
    /// instance and MODIFY on the lake table.
    pub async fn create_feed(&self, p: &Principal, req: CreateChangeFeed) -> AppResult<ChangeFeed> {
        let g = self.core.guard("createChangeFeed", p).await?;
        let source_table = pg_table(&req.source_table)?;
        let target = TableFullName::parse(&req.target_table)?;
        lake_catalog::application::system::ensure_writable(target.catalog.as_str(), p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), &req.instance).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        let (_, _, t) = resolve::table_by_name(uow.as_mut(), &target, false).await?;
        g.check("check table MODIFY", AuthzKind::Table, t.id)
            .await?;
        let mut feed = ChangeFeed {
            id: self.core.new_id(),
            workspace_id: p.tenant.workspace_id,
            instance_id: instance.id,
            source_table,
            target_table_id: t.id,
            target_table: t.full_name(),
            last_job_id: Uuid::nil(),
            applied_lsn: None,
            created_by: p.name.clone(),
            created_at: self.core.now(),
        };
        let run = FeedRun::Apply { backfill: true };
        let payload = feed_payload(&feed, &instance, &t.catalog_name, run);
        feed.last_job_id = queue(
            &self.core,
            uow.as_mut(),
            p,
            &p.name,
            (JobKind::ChangeFeed, payload),
        )
        .await?;
        uow.oltp().insert_feed(&feed).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(feed)
    }

    /// Change feeds of one instance (`instance` names it).
    pub async fn list_feeds(
        &self,
        p: &Principal,
        instance: &str,
        page: PageRequest,
    ) -> AppResult<(Vec<ChangeFeed>, Option<String>)> {
        let g = self.core.guard("listChangeFeeds", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let instance = instance_by_name(uow.as_mut(), instance).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        let mut cur = PageCursor::new(
            page.page_token.as_deref(),
            page.max_results,
            MAX_OLTP_ITEMS,
            MAX_OLTP_ITEMS,
        )?;
        while let Some(n) = cur.next_fetch() {
            let batch = uow.oltp().list_feeds(instance.id, cur.after(), n).await?;
            let ok = vec![true; batch.len()];
            cur.absorb(batch, ok, n, |f| f.source_table.clone());
        }
        Ok(cur.finish())
    }

    pub async fn get_feed(&self, p: &Principal, id: &str) -> AppResult<ChangeFeed> {
        let g = self.core.guard("getChangeFeed", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let feed = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_USE",
            AuthzKind::DatabaseInstance,
            feed.instance_id,
        )
        .await?;
        Ok(feed)
    }

    /// Forget the feed and queue the drop of its slot and publication, run as
    /// the caller; returns the cleanup job.
    pub async fn delete_feed(&self, p: &Principal, id: &str) -> AppResult<Uuid> {
        let g = self.core.guard("deleteChangeFeed", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let feed = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            feed.instance_id,
        )
        .await?;
        let instance = instance_by_id(uow.as_mut(), feed.instance_id).await?;
        let catalog = catalog_of(&feed.target_table);
        let payload = feed_payload(&feed, &instance, catalog, FeedRun::Drop);
        let target = CleanupTarget::ChangeFeed {
            change_feed_id: feed.id,
            instance_id: instance.id,
            source_table: feed.source_table.clone(),
        };
        let job = queue_cleanup(&self.core, uow.as_mut(), p, target, payload).await?;
        uow.oltp().delete_feed(feed.id).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(job)
    }

    /// Queue a run that applies every change committed since the last
    /// applied LSN, acting as the feed's creator.
    pub async fn refresh_feed(&self, p: &Principal, id: &str) -> AppResult<ChangeFeed> {
        let g = self.core.guard("refreshChangeFeed", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut feed = load(uow.as_mut(), id).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            feed.instance_id,
        )
        .await?;
        let instance = instance_by_id(uow.as_mut(), feed.instance_id).await?;
        let run = FeedRun::for_refresh(&feed);
        let payload = feed_payload(&feed, &instance, catalog_of(&feed.target_table), run);
        let creator = feed.created_by.clone();
        feed.last_job_id = queue(
            &self.core,
            uow.as_mut(),
            p,
            &creator,
            (JobKind::ChangeFeed, payload),
        )
        .await?;
        uow.oltp().update_feed(&feed).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(feed)
    }
}
