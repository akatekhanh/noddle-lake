//! Online tables (business-spec ai.feature_serving, phase 17 P17c): a
//! feature table published to a database instance of the workspace as a
//! read-only synced table. Created through the synced table's own path
//! (`synced::insert_synced_in`: same checks, same sync_table job), then
//! marked online (migration 0047). Refresh and delete are the synced
//! table's operations; deleting it removes the mark.

use std::collections::BTreeMap;

use super::synced::{insert_synced_in, refuse_policies};
use super::{OltpService, instance_by_id, instance_by_name};
use crate::domain::ai::feature_serving::{OnlineState, behind_source, default_online_table};
use crate::domain::oltp::pg_table;
use crate::domain::{SyncMode, SyncedTable};
use crate::ports::UnitOfWork;
use lake_catalog::application::resolve;
use lake_catalog::domain::{Table, TableFullName};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// The table property createFeatureTable keeps the primary keys in.
pub const PRIMARY_KEYS_PROPERTY: &str = "noddle.primary_keys";

/// createOnlineTable, as received.
#[derive(Clone, Debug, Default)]
pub struct CreateOnlineTable {
    /// catalog.schema.table of a feature table.
    pub feature_table: String,
    /// Database instance name.
    pub instance: String,
    /// Postgres schema.table; default online.<schema>__<table>.
    pub target_table: Option<String>,
    /// SNAPSHOT or TRIGGERED (default).
    pub mode: Option<String>,
}

/// An online table as listOnlineTables answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct OnlineTableView {
    pub synced: SyncedTable,
    /// The feature table's current full name (its recorded one once dropped).
    pub feature_table: String,
    pub primary_keys: Vec<String>,
    pub instance: String,
    pub state: OnlineState,
    /// The feature table's current snapshot (None once dropped).
    pub source_snapshot: Option<i64>,
    pub behind: bool,
}

/// The primary keys a feature table was created with, if it is one.
pub fn primary_keys(properties: &BTreeMap<String, String>) -> Option<Vec<String>> {
    let keys: Vec<String> = properties
        .get(PRIMARY_KEYS_PROPERTY)?
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(String::from)
        .collect();
    (!keys.is_empty()).then_some(keys)
}

fn snapshot_of(t: &Table) -> Option<i64> {
    t.metadata
        .as_ref()?
        .get("current-snapshot-id")?
        .as_i64()
        .filter(|s| *s >= 0)
}

/// The view of one online table, with its feature table read again.
pub(crate) async fn view(
    uow: &mut dyn UnitOfWork,
    synced: SyncedTable,
) -> AppResult<OnlineTableView> {
    let source = uow.tables().table_by_id(synced.source_table_id).await?;
    let instance = instance_by_id(uow, synced.instance_id).await?;
    let source_snapshot = source.as_ref().and_then(snapshot_of);
    let (feature_table, primary_keys) = match &source {
        Some(t) => (
            t.full_name(),
            primary_keys(&t.properties).unwrap_or_default(),
        ),
        None => (synced.source_table.clone(), vec![]),
    };
    Ok(OnlineTableView {
        state: OnlineState::of(&synced),
        behind: behind_source(&synced, source_snapshot),
        feature_table,
        primary_keys,
        instance: instance.name,
        source_snapshot,
        synced,
    })
}

/// SNAPSHOT or TRIGGERED, TRIGGERED when absent.
fn mode_of(raw: Option<&str>) -> AppResult<SyncMode> {
    Ok(match raw {
        Some(m) => SyncMode::parse(m)?,
        None => SyncMode::Triggered,
    })
}

fn require_feature_table(t: &Table) -> AppResult<()> {
    if primary_keys(&t.properties).is_some() {
        return Ok(());
    }
    Err(AppError::invalid(format!(
        "INVALID_PARAMETER_VALUE: {} is not a feature table (it has no primary keys)",
        t.full_name()
    )))
}

/// The Postgres table asked for, else online.<schema>__<table>.
fn target_of(raw: Option<&str>, t: &Table) -> AppResult<String> {
    Ok(match raw.map(str::trim) {
        Some(raw) if !raw.is_empty() => pg_table(raw)?,
        _ => pg_table(&default_online_table(&t.schema_name, &t.name))?,
    })
}

impl OltpService {
    /// Publish a feature table online: MANAGE on it, CAN_MANAGE on the
    /// instance, no row filter or column mask, one per workspace.
    pub async fn create_online_table(
        &self,
        p: &Principal,
        req: CreateOnlineTable,
    ) -> AppResult<OnlineTableView> {
        let g = self.core.guard("createOnlineTable", p).await?;
        let name = TableFullName::parse(&req.feature_table)?;
        let mode = mode_of(req.mode.as_deref())?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (_, _, t) = resolve::table_by_name(uow.as_mut(), &name, false).await?;
        g.check("check table MANAGE", AuthzKind::Table, t.id)
            .await?;
        require_feature_table(&t)?;
        let instance = instance_by_name(uow.as_mut(), &req.instance).await?;
        g.check(
            "check database_instance CAN_MANAGE",
            AuthzKind::DatabaseInstance,
            instance.id,
        )
        .await?;
        if uow.oltp().online_table(t.id).await?.is_some() {
            return Err(AppError::AlreadyExists(format!(
                "ALREADY_EXISTS: {} is already online in this workspace",
                t.full_name()
            )));
        }
        refuse_policies(uow.as_mut(), &t).await?;
        let target = target_of(req.target_table.as_deref(), &t)?;
        let synced =
            insert_synced_in(&self.core, uow.as_mut(), p, (&t, &instance), (target, mode)).await?;
        uow.oltp().insert_online(synced.id, t.id, &p.name).await?;
        let out = view(uow.as_mut(), synced).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(out)
    }

    /// The workspace's online tables whose feature table the caller may SELECT.
    pub async fn list_online_tables(&self, p: &Principal) -> AppResult<Vec<OnlineTableView>> {
        let g = self.core.guard("listOnlineTables", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let all = uow.oltp().online_tables().await?;
        let ids: Vec<_> = all.iter().map(|t| t.source_table_id).collect();
        let visible = g
            .filter("filter table SELECT", AuthzKind::Table, &ids)
            .await?;
        let mut out = Vec::new();
        for (synced, ok) in all.into_iter().zip(visible) {
            if ok {
                out.push(view(uow.as_mut(), synced).await?);
            }
        }
        Ok(out)
    }
}
