//! Feature tables (business-spec ai.feature_tables): catalog tables with
//! primary-key and optional timestamp-key metadata. The table is created
//! like any managed table (owned by the caller, CREATE TABLE on its
//! schema); the keys are kept as table properties and in the AI context's
//! own record, which the listing reads.

use std::collections::BTreeMap;

use super::AiService;
use crate::domain::ai::FeatureTable;
use crate::domain::ai::index::{FeatureColumn, feature_schema};
use lake_catalog::application::iceberg::CreateTable;
use lake_catalog::application::resolve;
use lake_catalog::domain::TableFullName;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::{AuthzKind, Principal};

/// Server maximum of listFeatureTables (the operation is not paged).
pub const MAX_FEATURE_TABLES: usize = 1000;

/// createFeatureTable, as received.
#[derive(Clone, Debug, Default)]
pub struct CreateFeatureTable {
    pub full_name: String,
    pub primary_keys: Vec<String>,
    pub timestamp_key: Option<String>,
    pub columns: Vec<FeatureColumn>,
    pub comment: Option<String>,
}

fn properties(req: &CreateFeatureTable) -> BTreeMap<String, String> {
    let mut props = BTreeMap::from([(
        "noddle.primary_keys".to_string(),
        req.primary_keys.join(","),
    )]);
    if let Some(ts) = &req.timestamp_key {
        props.insert("noddle.timestamp_key".into(), ts.clone());
    }
    if let Some(c) = &req.comment {
        props.insert("comment".into(), c.clone());
    }
    props
}

impl AiService {
    /// Feature tables the caller holds SELECT on, by full name.
    pub async fn list_feature_tables(&self, p: &Principal) -> AppResult<Vec<FeatureTable>> {
        let g = self.core.guard("listFeatureTables", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let rows = uow.ai().feature_tables(None, MAX_FEATURE_TABLES).await?;
        drop(uow);
        let ids: Vec<_> = rows.iter().map(|f| f.table_id).collect();
        let visible = g
            .filter("filter table SELECT", AuthzKind::Table, &ids)
            .await?;
        Ok(rows
            .into_iter()
            .zip(visible)
            .filter_map(|(f, ok)| ok.then_some(f))
            .collect())
    }

    /// Create the table and mark it as a feature table.
    pub async fn create_feature_table(
        &self,
        p: &Principal,
        req: CreateFeatureTable,
    ) -> AppResult<FeatureTable> {
        let g = self.core.guard("createFeatureTable", p).await?;
        let name = TableFullName::parse(&req.full_name)?;
        let schema_json = feature_schema(
            &req.columns,
            &req.primary_keys,
            req.timestamp_key.as_deref(),
        )?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) =
            resolve::schema(uow.as_mut(), name.catalog.as_str(), name.schema.as_str()).await?;
        g.check("check schema CREATE TABLE", AuthzKind::Schema, s.id)
            .await?;
        let schema = serde_json::from_value(schema_json)
            .map_err(|e| AppError::internal(format!("feature schema: {e}")))?;
        let create = CreateTable {
            name: name.table.to_string(),
            location: None,
            schema,
            partition_spec: None,
            write_order: None,
            stage_create: false,
            properties: properties(&req),
        };
        let (table, ops) = self
            .iceberg
            .create_in(uow.as_mut(), p, (&c, &s), create)
            .await?;
        let feature = FeatureTable {
            table_id: table.id,
            full_name: table.full_name(),
            primary_keys: req.primary_keys,
            timestamp_key: req.timestamp_key,
            owner: p.name.clone(),
            comment: req.comment,
        };
        uow.ai().insert_feature_table(&feature).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(feature)
    }
}
