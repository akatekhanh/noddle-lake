//! A space's grounding: its assets' catalog metadata read as the asker
//! (getTable, and getMetricView for metric views) with a catalog token for
//! the asker, so an asset the asker may not browse answers NOT_FOUND and
//! is left out, never named. Names, types, comments and metric view fields
//! only (domain::assistant::grounding).

use std::sync::Arc;

use serde_json::Value;
use tokio::task::JoinSet;

use crate::domain::AiError;
use crate::domain::assistant::grounding::{MAX_TABLES, TableMeta, metric_meta, table_meta};
use crate::domain::qa::Asset;
use crate::ports::assistant::{AssistantControl, CatalogReader};

/// ok, partial (a catalog read failed) or unavailable (no catalog token).
pub type Grounding = &'static str;

type Lookup = (
    Result<Option<Value>, AiError>,
    Option<Result<Option<Value>, AiError>>,
);

/// The visible assets' metadata, in the space's order.
pub async fn ground(
    defaults: &dyn AssistantControl,
    catalog: &Arc<dyn CatalogReader>,
    token: &str,
    assets: &[Asset],
) -> Result<(Vec<TableMeta>, Grounding), AiError> {
    let catalog_token = match defaults.catalog_token(token).await {
        Ok(Some(t)) => t,
        Ok(None) => return Ok((vec![], "unavailable")),
        Err(AiError::Unauthenticated(m)) => return Err(AiError::Unauthenticated(m)),
        Err(e) => {
            tracing::warn!("Q&A grounding skipped: {e}");
            return Ok((vec![], "unavailable"));
        }
    };
    let mut set = JoinSet::new();
    for (i, asset) in assets.iter().take(MAX_TABLES).enumerate() {
        let (catalog, token, asset) = (catalog.clone(), catalog_token.clone(), asset.clone());
        set.spawn(async move {
            let info = catalog.table(&token, &asset.full_name).await;
            let view = match (&info, asset.is_metric_view()) {
                (Ok(Some(_)), true) => Some(catalog.metric_view(&token, &asset.full_name).await),
                _ => None,
            };
            (i, (info, view) as Lookup)
        });
    }
    let mut all = set.join_all().await;
    all.sort_by_key(|(i, _)| *i);
    let mut partial = false;
    let mut tables = Vec::new();
    for (_, (info, view)) in all {
        let Some(mut meta) = info
            .unwrap_or_else(|_| {
                partial = true;
                None
            })
            .as_ref()
            .and_then(table_meta)
        else {
            continue;
        };
        if let Some(view) = view {
            let view = view.unwrap_or_else(|_| {
                partial = true;
                None
            });
            meta.metric = view.as_ref().and_then(metric_meta);
        }
        tables.push(meta);
    }
    Ok((tables, if partial { "partial" } else { "ok" }))
}
