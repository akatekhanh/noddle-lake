//! Dashboards (business-spec dashboards, workspace_objects dashboard): a
//! definition kept as a draft and, once published, as a published copy.
//! The definition is M1 - datasets name SQL and parameters, never rows.

mod definition;
mod levels;
#[cfg(test)]
pub(crate) mod tests;

use chrono::{DateTime, Utc};
use lake_kernel::domain::DomainError;
use uuid::Uuid;

pub use definition::{
    Agg, Dataset, Definition, Encodings, Filter, FilterKind, MAX_TITLE_LEN, Page, ParamType,
    Parameter, Position, Refresh, Widget, WidgetType, is_identifier,
};
pub use levels::{DashboardLevel, dashboard_change};

/// The published version: a copy of the draft at publish time.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub definition: Definition,
    pub published_at: DateTime<Utc>,
    pub published_by: String,
}

/// A dashboard of a workspace.
#[derive(Clone, Debug, PartialEq)]
pub struct Dashboard {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner: String,
    pub draft: Definition,
    pub published: Option<Published>,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub updated_at: DateTime<Utc>,
    pub updated_by: String,
}

impl Dashboard {
    /// Whether the draft differs from the published version (always true
    /// before the first publish).
    pub fn has_unpublished_changes(&self) -> bool {
        self.published
            .as_ref()
            .is_none_or(|p| p.definition != self.draft)
    }

    /// The title a caller at `level` sees: the draft's from CAN_RUN up,
    /// else the published one (the draft's before the first publish).
    pub fn title_for(&self, level: Option<DashboardLevel>) -> &str {
        match (
            &self.published,
            level.is_some_and(DashboardLevel::sees_draft),
        ) {
            (Some(p), false) => &p.definition.title,
            _ => &self.draft.title,
        }
    }

    /// Copy the draft into the published version.
    pub fn publish(&mut self, by: &str, at: DateTime<Utc>) {
        self.published = Some(Published {
            definition: self.draft.clone(),
            published_at: at,
            published_by: by.to_string(),
        });
    }
}

/// listDashboards' page key: (draft title, id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardKey {
    pub title: String,
    pub id: Uuid,
}

impl DashboardKey {
    pub fn of(d: &Dashboard) -> Self {
        DashboardKey {
            title: d.draft.title.clone(),
            id: d.id,
        }
    }

    /// `<id>:<title>`; ids hold no colon, titles may.
    pub fn encode(&self) -> String {
        format!("{}:{}", self.id, self.title)
    }

    pub fn decode(raw: &str) -> Result<Self, DomainError> {
        let bad = || DomainError::Invalid("malformed page_token".into());
        let (id, title) = raw.split_once(':').ok_or_else(bad)?;
        Ok(DashboardKey {
            title: title.to_string(),
            id: Uuid::parse_str(id).map_err(|_| bad())?,
        })
    }
}
