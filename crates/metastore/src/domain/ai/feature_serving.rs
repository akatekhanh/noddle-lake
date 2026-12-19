//! Online feature serving (business-spec ai.feature_serving, phase 17
//! P17c): served entities of entity_type feature_spec, the state of an
//! online table (a synced table of a feature table) and its default
//! Postgres name. Feature specs themselves are lake-catalog function
//! securables (`lake_catalog::domain::feature_spec`).

use super::config::{EntityTarget, ServedEntity, ServingConfig};
use crate::domain::SyncedTable;
use lake_kernel::domain::DomainError;

/// Postgres schema online tables go to by default.
pub const ONLINE_SCHEMA: &str = "online";
const MAX_PG_IDENT: usize = 63;

impl ServedEntity {
    /// The feature spec a served entity of entity_type feature_spec names.
    pub(super) fn feature_spec_target(&self) -> Result<EntityTarget<'_>, DomainError> {
        let spec = self
            .entity_name
            .as_deref()
            .filter(|n| n.split('.').count() == 3 && !n.split('.').any(str::is_empty))
            .ok_or_else(|| {
                DomainError::Invalid(format!(
                    "served entity {} of entity_type feature_spec needs entity_name catalog.schema.spec",
                    self.name
                ))
            })?;
        if self.external_model.is_some() || self.entity_version.is_some() {
            return Err(DomainError::Invalid(format!(
                "served entity {} serves a feature spec: it has no external_model or entity_version",
                self.name
            )));
        }
        Ok(EntityTarget::FeatureSpec { spec })
    }
}

/// Feature specs named by the served entities, each once.
pub fn feature_specs(config: &ServingConfig) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for e in &config.served_entities {
        if let Ok(EntityTarget::FeatureSpec { spec }) = e.target()
            && !out.contains(&spec)
        {
            out.push(spec);
        }
    }
    out
}

/// openapi OnlineTable.state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnlineState {
    /// The first copy has not landed yet.
    Provisioning,
    /// The copy served is the one last queued.
    Online,
    /// A newer copy than the one served is queued.
    Syncing,
}

impl OnlineState {
    pub fn of(t: &SyncedTable) -> Self {
        match t.synced_snapshot_id {
            None => OnlineState::Provisioning,
            Some(served) if served == t.snapshot_id => OnlineState::Online,
            Some(_) => OnlineState::Syncing,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OnlineState::Provisioning => "PROVISIONING",
            OnlineState::Online => "ONLINE",
            OnlineState::Syncing => "SYNCING",
        }
    }
}

/// Whether the copy served is older than the source's current snapshot.
pub fn behind_source(t: &SyncedTable, source_snapshot: Option<i64>) -> bool {
    match (t.synced_snapshot_id, source_snapshot) {
        (Some(served), Some(current)) => served != current,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

/// A plain Postgres name made of `raw`: lowercase letters, digits and `_`
/// (anything else becomes `_`), not starting with a digit, at most 63.
fn pg_name(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out.truncate(MAX_PG_IDENT);
    out
}

/// `online.<schema>__<table>` for feature table `catalog.schema.table`.
pub fn default_online_table(schema: &str, table: &str) -> String {
    format!("{ONLINE_SCHEMA}.{}", pg_name(&format!("{schema}__{table}")))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::domain::SyncMode;
    use crate::domain::oltp::pg_table;

    fn config(v: serde_json::Value) -> Result<ServingConfig, DomainError> {
        serde_json::from_value::<ServingConfig>(v)
            .map_err(|e| DomainError::Invalid(e.to_string()))?
            .validated()
    }

    #[test]
    fn a_feature_spec_entity_names_its_spec() {
        let c = config(json!({"served_entities": [
            {"name": "fs", "entity_name": "main.ml.churn_spec", "entity_type": "feature_spec"}
        ]}))
        .unwrap();
        assert_eq!(feature_specs(&c), vec!["main.ml.churn_spec"]);
        assert!(c.models().is_empty() && c.connections().is_empty());
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back["served_entities"][0]["entity_type"], "feature_spec");
        assert!(
            config(json!({"served_entities": [
                {"name": "fs", "entity_name": "main.ml", "entity_type": "feature_spec"}
            ]}))
            .is_err()
        );
        assert!(
            config(json!({"served_entities": [
                {"name": "fs", "entity_name": "main.ml.s", "entity_version": "1", "entity_type": "feature_spec"}
            ]}))
            .is_err()
        );
    }

    fn synced(snapshot: i64, served: Option<i64>) -> SyncedTable {
        let id = Uuid::nil();
        SyncedTable {
            id,
            workspace_id: id,
            instance_id: id,
            source_table_id: id,
            source_table: "c.s.t".into(),
            target_table: "online.s__t".into(),
            mode: SyncMode::Triggered,
            snapshot_id: snapshot,
            synced_snapshot_id: served,
            last_job_id: id,
            created_by: "ann".into(),
            created_at: Utc::now(),
            synced_at: None,
        }
    }

    #[test]
    fn state_and_freshness_follow_the_synced_snapshots() {
        assert_eq!(OnlineState::of(&synced(5, None)), OnlineState::Provisioning);
        assert_eq!(OnlineState::of(&synced(5, Some(5))), OnlineState::Online);
        assert_eq!(OnlineState::of(&synced(6, Some(5))), OnlineState::Syncing);
        assert!(!behind_source(&synced(5, Some(5)), Some(5)));
        assert!(behind_source(&synced(5, Some(5)), Some(7)));
        assert!(behind_source(&synced(5, None), Some(5)));
    }

    #[test]
    fn default_names_are_plain_postgres_names() {
        let name = default_online_table("Sales-EU", "Customer Features");
        assert_eq!(name, "online.sales_eu__customer_features");
        assert!(pg_table(&name).is_ok());
        let long = default_online_table(&"s".repeat(40), &"t".repeat(40));
        assert!(pg_table(&long).is_ok());
        assert!(pg_table(&default_online_table("1x", "t")).is_ok());
    }
}
