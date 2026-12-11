//! Serving marts: a lake table copied into the serving engine at a pinned
//! Iceberg snapshot (ADR-007, AC-SERVE-02). The metastore only records names;
//! the data plane writes the copy.

use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Mart {
    pub id: Uuid,
    pub workspace_id: Uuid,
    /// Target table name in the serving engine.
    pub name: String,
    pub source_table_id: Uuid,
    /// catalog.schema.table at the time the mart was created.
    pub source_table: String,
    /// Snapshot the latest copy job was pinned to.
    pub snapshot_id: i64,
    /// Snapshot of the last copy that completed, if any.
    pub served_snapshot_id: Option<i64>,
    pub last_job_id: Uuid,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub refreshed_at: Option<DateTime<Utc>>,
}

impl Mart {
    /// Serving-engine database of a workspace: `ws_<uuid without dashes>`.
    pub fn target_database(workspace_id: Uuid) -> String {
        format!("ws_{}", workspace_id.simple())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_database_has_no_dashes() {
        let ws = Uuid::from_u128(0x1234);
        assert_eq!(
            Mart::target_database(ws),
            "ws_00000000000000000000000000001234"
        );
    }
}
