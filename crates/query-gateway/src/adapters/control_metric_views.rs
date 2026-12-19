//! The gateway channel's metric view call (phase 15), next to `control`:
//! `POST metric-views {tables}` with the caller's data token. Names, ids
//! and definitions (M1) travel; never a row.

use serde::Deserialize;
use uuid::Uuid;

use super::control::ControlChannel;
use crate::domain::metric_view::MetricViewDef;
use crate::ports::warehouse::{ControlError, StatementMetricView};

#[derive(Deserialize)]
struct ViewDto {
    full_name: String,
    table_id: Uuid,
    select: bool,
    #[serde(default)]
    spec: Option<MetricViewDef>,
}

#[derive(Deserialize)]
struct ViewsDto {
    metric_views: Vec<ViewDto>,
}

impl ControlChannel {
    /// The metric views among `tables`; a metastore without the route has none.
    pub(super) async fn statement_metric_views(
        &self,
        data_token: &str,
        tables: &[String],
    ) -> Result<Vec<StatementMetricView>, ControlError> {
        let body = serde_json::json!({ "tables": tables });
        let dto: Option<ViewsDto> = match self.post("metric-views", Some(data_token), &body).await {
            Ok(dto) => dto,
            Err(ControlError::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        Ok(dto
            .map(|d| d.metric_views)
            .unwrap_or_default()
            .into_iter()
            .map(|v| StatementMetricView {
                full_name: v.full_name,
                table_id: v.table_id,
                select: v.select,
                spec: v.spec,
            })
            .collect())
    }
}
