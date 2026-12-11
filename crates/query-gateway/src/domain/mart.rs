//! Serving names and the mart COMMENT the data-plane agent writes (shared
//! interface): mart `<name>` of workspace W is `ws_<W without dashes>.<name>`,
//! read by `ws_<W without dashes>_ro`; its COMMENT is JSON
//! {source_table_id, snapshot_id}.

use serde::Deserialize;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceDatabase {
    pub database: String,
    pub reader: String,
}

impl WorkspaceDatabase {
    pub fn for_workspace(workspace_id: Uuid) -> Self {
        let database = format!("ws_{}", workspace_id.simple());
        Self {
            reader: format!("{database}_ro"),
            database,
        }
    }
}

/// Where a mart came from; its source table's SELECT guards it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MartSource {
    pub source_table_id: Uuid,
    pub snapshot_id: i64,
}

impl MartSource {
    /// None for a table without our comment: not a mart.
    pub fn from_comment(comment: &str) -> Option<Self> {
        serde_json::from_str(comment).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_comments_follow_the_shared_interface() {
        let ws = WorkspaceDatabase::for_workspace(Uuid::nil());
        assert_eq!(ws.database, "ws_00000000000000000000000000000000");
        assert_eq!(ws.reader, "ws_00000000000000000000000000000000_ro");
        let id = Uuid::new_v4();
        let comment = format!(r#"{{"source_table_id":"{id}","snapshot_id":7}}"#);
        assert_eq!(
            MartSource::from_comment(&comment).map(|m| m.source_table_id),
            Some(id)
        );
        assert_eq!(MartSource::from_comment("daily rollup"), None);
    }
}
