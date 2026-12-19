//! Metric views in a warehouse statement (business-spec metric_views,
//! phase 15): before statement::check, the control plane says which of the
//! statement's tables are metric views and whether the caller may SELECT
//! each; the statement is then expanded over the views' sources
//! (domain::metric_view), so every source is read as the caller with the
//! usual table checks and policies (caller's rights).

use super::query::{DetailedError, QueryError};
use crate::domain::metric_view::{self, Views};
use crate::domain::statement::Defaults;
use crate::ports::warehouse::ControlPlane;

/// A statement with its metric views expanded.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Expanded {
    pub sql: String,
    /// The metric views it read (`catalog.schema.name`), for history.
    pub views: Vec<String>,
}

/// Expand the metric views `sql` reads; SELECT on each is required (a
/// refusal names the view).
pub(super) async fn expand(
    control: &dyn ControlPlane,
    token: &str,
    sql: &str,
    defaults: &Defaults,
) -> Result<Expanded, DetailedError> {
    let names: Vec<String> = metric_view::referenced(sql, defaults).into_iter().collect();
    let found = if names.is_empty() {
        vec![]
    } else {
        control
            .metric_views(token, &names)
            .await
            .map_err(QueryError::from)?
    };
    let mut views = Views::new();
    for v in found {
        let Some(spec) = v.spec.filter(|_| v.select) else {
            return Err(DetailedError::no_select(&v.full_name));
        };
        views.insert(v.full_name, spec);
    }
    let sql = metric_view::expand(sql, defaults, &views)
        .map_err(|e| QueryError::Invalid(e.to_string()))?;
    Ok(Expanded {
        sql,
        views: views.into_keys().collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::domain::statements::HistoryEntry;
    use crate::ports::warehouse::{
        ControlError, DatabaseSession, StatementMetricView, WarehouseSession,
    };

    /// Answers metric-views only, with `select` for the one view it knows.
    struct Control {
        select: bool,
        asked: Mutex<Vec<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl ControlPlane for Control {
        async fn warehouse_session(
            &self,
            _: &str,
            _: Uuid,
            _: Uuid,
        ) -> Result<WarehouseSession, ControlError> {
            Err(ControlError::Unavailable("not here".into()))
        }
        async fn database_session(
            &self,
            _: &str,
            _: &str,
        ) -> Result<DatabaseSession, ControlError> {
            Err(ControlError::Unavailable("not here".into()))
        }
        async fn report_history(&self, _: &[HistoryEntry]) -> Result<(), ControlError> {
            Ok(())
        }
        async fn metric_views(
            &self,
            _: &str,
            tables: &[String],
        ) -> Result<Vec<StatementMetricView>, ControlError> {
            self.asked.lock().unwrap().push(tables.to_vec());
            let spec = json!({
                "source": "main.sales.orders",
                "dimensions": [{"name": "region", "expr": "source.region"}],
                "measures": [{"name": "revenue", "expr": "SUM(source.amount)"}]
            });
            Ok(tables
                .iter()
                .filter(|t| t.as_str() == "main.sales.mv")
                .map(|t| StatementMetricView {
                    full_name: t.clone(),
                    table_id: Uuid::nil(),
                    select: self.select,
                    spec: self
                        .select
                        .then(|| serde_json::from_value(spec.clone()).unwrap()),
                })
                .collect())
        }
    }

    fn control(select: bool) -> Control {
        Control {
            select,
            asked: Mutex::new(vec![]),
        }
    }

    fn defaults() -> Defaults {
        Defaults {
            catalog: Some("main".into()),
            schema: Some("sales".into()),
        }
    }

    // covers("AC-AI15-02")
    #[tokio::test]
    async fn a_metric_view_needs_select_and_is_expanded_over_its_sources() {
        let sql = "SELECT region, MEASURE(revenue) FROM mv GROUP BY ALL";
        let denied = expand(&control(false), "t", sql, &defaults()).await;
        let denied = denied.unwrap_err();
        // The copy is unchanged; the details name the view (G1).
        let copy = super::super::query::NO_SELECT;
        assert_eq!(denied.error, QueryError::PermissionDenied(copy.into()));
        assert_eq!(
            denied.details,
            [crate::domain::refusal::RefusedSecurable::select_on(
                "main.sales.mv"
            )]
        );

        let c = control(true);
        let out = expand(&c, "t", sql, &defaults()).await.unwrap();
        assert_eq!(
            out.sql,
            "SELECT source.region AS \"region\", SUM(source.amount) AS \"revenue\" \
             FROM \"main\".\"sales\".\"orders\" AS \"source\" GROUP BY ALL"
        );
        assert_eq!(out.views, ["main.sales.mv"]);
        assert_eq!(
            *c.asked.lock().unwrap(),
            [vec!["main.sales.mv".to_string()]]
        );

        let plain = "SELECT 1";
        let c = control(true);
        let out = expand(&c, "t", plain, &defaults()).await.unwrap();
        assert_eq!(out.sql, plain);
        assert!(c.asked.lock().unwrap().is_empty(), "no tables, no call");
    }
}
