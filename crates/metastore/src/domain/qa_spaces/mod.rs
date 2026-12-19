//! Q&A spaces (phase 16, business-spec ai.qa_spaces, workspace_objects
//! qa_space): a definition of curated assets, instructions, trusted
//! queries, sample questions and benchmarks. The definition is M1; the
//! questions asked and the rows answers return are never seen here.
//!
//! The ACL ladder is the dashboards' (CAN_VIEW < CAN_RUN < CAN_EDIT <
//! CAN_MANAGE < IS_OWNER), reused as is.

mod definition;
#[cfg(test)]
pub(crate) mod tests;

use chrono::{DateTime, Utc};
use lake_kernel::domain::DomainError;
use uuid::Uuid;

pub use super::dashboards::DashboardLevel as QaSpaceLevel;
pub use super::dashboards::dashboard_change as qa_space_change;
pub use definition::{
    Asset, AssetType, Benchmark, Definition, MAX_ASSETS, ParamType, TrustedParameter, TrustedQuery,
};

/// A Q&A space of a workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct QaSpace {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner: String,
    pub definition: Definition,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub updated_at: DateTime<Utc>,
    pub updated_by: String,
}

/// CAN_EDIT and above see (and change) instructions, trusted queries and
/// benchmarks; below, they are curation material the space keeps to itself.
pub fn sees_curation(level: Option<QaSpaceLevel>) -> bool {
    level.is_some_and(QaSpaceLevel::edits)
}

impl QaSpace {
    /// The definition a caller at `level` sees.
    pub fn definition_for(&self, level: Option<QaSpaceLevel>) -> Definition {
        if sees_curation(level) {
            return self.definition.clone();
        }
        self.definition.without_curation()
    }
}

/// listQaSpaces' page key: (title, id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QaSpaceKey {
    pub title: String,
    pub id: Uuid,
}

impl QaSpaceKey {
    pub fn of(s: &QaSpace) -> Self {
        QaSpaceKey {
            title: s.definition.title.clone(),
            id: s.id,
        }
    }

    /// `<id>:<title>`; ids hold no colon, titles may.
    pub fn encode(&self) -> String {
        format!("{}:{}", self.id, self.title)
    }

    pub fn decode(raw: &str) -> Result<Self, DomainError> {
        let bad = || DomainError::Invalid("malformed page_token".into());
        let (id, title) = raw.split_once(':').ok_or_else(bad)?;
        Ok(QaSpaceKey {
            title: title.to_string(),
            id: Uuid::parse_str(id).map_err(|_| bad())?,
        })
    }
}
