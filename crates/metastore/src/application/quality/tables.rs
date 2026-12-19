//! A monitor's two metric tables: created empty in the output schema at
//! creation, owned by the creator - or adopted when a table of that name
//! already belongs to this monitored table (a monitor deleted and created
//! again keeps writing the same tables).

use std::collections::BTreeMap;

use uuid::Uuid;

use super::QualityService;
use crate::domain::quality::StoredMonitor;
use crate::ports::UnitOfWork;
use lake_catalog::application::iceberg::CreateTable;
use lake_catalog::domain::monitor::{
    DRIFT_COLUMNS, PROFILE_COLUMNS, iceberg_schema, metric_table_names,
};
use lake_catalog::domain::{Catalog, Schema, Table};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{Principal, TupleOp};

/// Table property naming the monitored table a metric table belongs to.
pub(super) const MONITOR_PROPERTY: &str = "noddle.quality_monitor";

fn belongs_to(t: &Table, monitored: &Table) -> bool {
    t.properties.get(MONITOR_PROPERTY) == Some(&monitored.id.to_string())
}

impl QualityService {
    /// The profile and drift tables' ids, created or adopted, and the
    /// tuples of the created ones.
    pub(super) async fn metric_tables(
        &self,
        uow: &mut dyn UnitOfWork,
        p: &Principal,
        place: (&Catalog, &Schema),
        monitored: &Table,
    ) -> AppResult<((Uuid, Uuid), Vec<TupleOp>)> {
        let (profile, drift) = metric_table_names(&monitored.name);
        let mut ops = Vec::new();
        let mut ids = Vec::new();
        for (name, columns, what) in [
            (profile, PROFILE_COLUMNS, "profile"),
            (drift, DRIFT_COLUMNS, "drift"),
        ] {
            if let Some(existing) = uow.tables().table_by_name(place.1.id, &name, false).await? {
                if !belongs_to(&existing, monitored) {
                    return Err(AppError::AlreadyExists(format!(
                        "ALREADY_EXISTS: {} exists and is not this monitor's {what} metrics table",
                        existing.full_name()
                    )));
                }
                ids.push(existing.id);
                continue;
            }
            let schema = serde_json::from_value(iceberg_schema(columns))
                .map_err(|e| AppError::internal(format!("metric table schema: {e}")))?;
            let properties = BTreeMap::from([
                (MONITOR_PROPERTY.to_string(), monitored.id.to_string()),
                (
                    "comment".to_string(),
                    format!(
                        "Quality monitor {what} metrics of {}",
                        monitored.full_name()
                    ),
                ),
            ]);
            let req = CreateTable {
                name,
                location: None,
                schema,
                partition_spec: None,
                write_order: None,
                stage_create: false,
                properties,
            };
            let (t, new_ops) = self.iceberg.create_in(uow, p, place, req).await?;
            ops.extend(new_ops);
            ids.push(t.id);
        }
        Ok(((ids[0], ids[1]), ops))
    }
}

/// The metric tables' current full names; a dropped one keeps the name it
/// would have in the output schema.
pub(super) async fn current_names(
    uow: &mut dyn UnitOfWork,
    monitored: &Table,
    m: &StoredMonitor,
) -> AppResult<(String, String)> {
    let (profile, drift) = metric_table_names(&monitored.name);
    let schema = m.definition.output_schema_name.clone().unwrap_or_default();
    let fallback = |n: &str| format!("{}.{schema}.{n}", monitored.catalog_name);
    let mut out = Vec::new();
    for (id, name) in [(m.profile_table_id, profile), (m.drift_table_id, drift)] {
        let current = match id {
            Some(id) => uow.tables().table_by_id(id).await?.map(|t| t.full_name()),
            None => None,
        };
        out.push(current.unwrap_or_else(|| fallback(&name)));
    }
    Ok((out[0].clone(), out[1].clone()))
}

/// A metric table of the monitor, as it is now: (schema, table) names.
pub(super) async fn metric_table(
    uow: &mut dyn UnitOfWork,
    id: Option<Uuid>,
    what: &str,
) -> AppResult<Table> {
    let table = match id {
        Some(id) => uow.tables().table_by_id(id).await?,
        None => None,
    };
    table.ok_or_else(|| {
        AppError::FailedPrecondition(format!(
            "FAILED_PRECONDITION: the monitor's {what} metrics table was dropped; delete and recreate the monitor"
        ))
    })
}
