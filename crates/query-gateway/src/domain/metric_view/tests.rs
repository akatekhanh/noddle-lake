//! Golden tests of the metric view expansion, and its interplay with the
//! table checks (statement::check) and the policy rewrite (federation).

use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::domain::federation::{ForeignRule, engine_name, govern};
use crate::domain::statement::check;

const VIEW: &str = "main.sales.sales_metrics";

fn def() -> MetricViewDef {
    serde_json::from_value(json!({
        "version": "0.1",
        "source": "main.sales.orders",
        "filter": "source.status <> 'cancelled'",
        "joins": [{
            "name": "customers",
            "source": "main.sales.customers",
            "on": "source.customer_id = customers.id",
            "joins": [{"name": "regions", "source": "main.ref.regions", "using": ["region_id"]}]
        }],
        "dimensions": [
            {"name": "region", "expr": "regions.name", "comment": "Sales region"},
            {"name": "order_month", "expr": "date_trunc('month', source.ordered_at)"}
        ],
        "measures": [
            {"name": "revenue", "expr": "SUM(source.amount)", "format": "currency:USD"},
            {"name": "orders", "expr": "COUNT(DISTINCT source.id)"},
            {"name": "avg_ticket", "expr": "SUM(source.amount) / NULLIF(COUNT(*), 0)"}
        ]
    }))
    .unwrap()
}

fn defaults() -> Defaults {
    Defaults {
        catalog: Some("main".into()),
        schema: Some("sales".into()),
    }
}

fn views() -> Views {
    BTreeMap::from([(VIEW.to_string(), def())])
}

fn expanded(sql: &str) -> String {
    expand(sql, &defaults(), &views()).unwrap()
}

fn refused(sql: &str) -> String {
    expand(sql, &defaults(), &views()).unwrap_err().to_string()
}

const FROM: &str = "FROM \"main\".\"sales\".\"orders\" AS \"source\" \
     LEFT OUTER JOIN \"main\".\"sales\".\"customers\" AS \"customers\" ON source.customer_id = customers.id \
     LEFT OUTER JOIN \"main\".\"ref\".\"regions\" AS \"regions\" USING(region_id)";

// covers("AC-AI15-03")
#[test]
fn dimensions_measures_joins_and_the_filter_become_plain_sql() {
    let out = expanded(
        "SELECT region, MEASURE(revenue), MEASURE(avg_ticket) AS ticket FROM main.sales.sales_metrics \
         WHERE order_month >= DATE '2026-01-01' GROUP BY ALL ORDER BY revenue DESC LIMIT 10",
    );
    assert_eq!(
        out,
        format!(
            "SELECT regions.name AS \"region\", SUM(source.amount) AS \"revenue\", \
             (SUM(source.amount) / NULLIF(COUNT(*), 0)) AS ticket {FROM} \
             WHERE (source.status <> 'cancelled') AND (date_trunc('month', source.ordered_at) >= DATE '2026-01-01') \
             GROUP BY ALL ORDER BY revenue DESC LIMIT 10"
        )
    );
}

// covers("AC-AI15-03")
#[test]
fn aliases_defaults_group_by_having_and_nested_queries() {
    let out = expanded(
        "SELECT m.region, MEASURE(m.orders) AS n FROM sales_metrics AS m \
         GROUP BY m.region HAVING MEASURE(revenue) > 100",
    );
    assert_eq!(
        out,
        format!(
            "SELECT regions.name AS \"region\", COUNT(DISTINCT source.id) AS n {FROM} \
             WHERE source.status <> 'cancelled' GROUP BY regions.name HAVING SUM(source.amount) > 100"
        )
    );
    // In a CTE, joined with another table outside it.
    let cte = expanded(
        "WITH r AS (SELECT region, MEASURE(revenue) AS rev FROM sales.sales_metrics GROUP BY ALL) \
         SELECT r.region, r.rev, t.goal FROM r JOIN main.sales.targets AS t ON r.region = t.region",
    );
    assert!(
        cte.starts_with(&format!(
            "WITH r AS (SELECT regions.name AS \"region\", SUM(source.amount) AS rev {FROM}"
        )),
        "{cte}"
    );
    assert!(cte.ends_with("SELECT r.region, r.rev, t.goal FROM r JOIN main.sales.targets AS t ON r.region = t.region"), "{cte}");
    // A subquery in a SELECT over another table.
    let sub = expanded(
        "SELECT * FROM main.sales.targets WHERE region IN (SELECT region FROM main.sales.sales_metrics)",
    );
    assert!(
        sub.contains(&format!(
            "IN (SELECT regions.name AS \"region\" {FROM} WHERE source.status <> 'cancelled')"
        )),
        "{sub}"
    );
}

#[test]
fn a_sql_source_becomes_a_derived_table() {
    let mut d = def();
    d.source = "SELECT * FROM main.sales.orders WHERE amount > 0".into();
    d.joins.clear();
    d.filter = None;
    d.dimensions[0].expr = "source.region".into();
    let views = BTreeMap::from([(VIEW.to_string(), d)]);
    let out = expand(
        "SELECT region, MEASURE(orders) FROM sales_metrics GROUP BY ALL",
        &defaults(),
        &views,
    )
    .unwrap();
    assert_eq!(
        out,
        "SELECT source.region AS \"region\", COUNT(DISTINCT source.id) AS \"orders\" \
         FROM (SELECT * FROM main.sales.orders WHERE amount > 0) AS \"source\" GROUP BY ALL"
    );
}

// covers("AC-AI15-03")
#[test]
fn unknown_names_bare_measures_and_star_are_refused_naming_them() {
    assert_eq!(
        refused("SELECT MEASURE(profit) FROM sales_metrics"),
        "INVALID_PARAMETER_VALUE: profit is not a measure of the metric view main.sales.sales_metrics"
    );
    assert_eq!(
        refused("SELECT country, MEASURE(revenue) FROM sales_metrics GROUP BY ALL"),
        "INVALID_PARAMETER_VALUE: country is not a dimension of the metric view main.sales.sales_metrics"
    );
    assert!(
        refused("SELECT region, revenue FROM sales_metrics")
            .contains("read it as MEASURE(revenue)")
    );
    assert!(
        refused("SELECT * FROM sales_metrics").contains("SELECT * does not read the metric view")
    );
    assert!(
        refused("SELECT MEASURE(revenue + 1) FROM sales_metrics")
            .contains("takes one measure name")
    );
    assert!(
        refused("SELECT region FROM sales_metrics AS m JOIN main.sales.targets AS t ON m.region = t.region")
            .contains("must be the only relation")
    );
    assert!(refused("SELECT x.region FROM sales_metrics AS m").contains("qualified with m"));
    assert!(
        expand(
            "SELECT MEASURE(revenue) FROM main.sales.orders",
            &defaults(),
            &BTreeMap::new()
        )
        .unwrap_err()
        .to_string()
        .contains("name the metric view in the FROM")
    );
}

#[test]
fn statements_without_metric_views_are_untouched() {
    let sql = "SELECT measurement, count(*) FROM main.sales.orders GROUP BY 1";
    assert_eq!(expand(sql, &defaults(), &views()).unwrap(), sql);
    assert_eq!(expand(sql, &defaults(), &BTreeMap::new()).unwrap(), sql);
    assert_eq!(expand("not sql", &defaults(), &views()).unwrap(), "not sql");
    let names = referenced(
        "WITH x AS (SELECT 1) SELECT * FROM x, sales_metrics, ref.regions, other.c.d.e",
        &defaults(),
    );
    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        ["main.ref.regions", "main.sales.sales_metrics"]
    );
}

// covers("AC-AI15-02")
#[test]
fn the_sources_are_what_the_table_checks_and_the_policy_rewrite_see() {
    let out = expanded("SELECT region, MEASURE(revenue) FROM sales_metrics GROUP BY ALL");
    let checked = check(&out, &defaults(), &[]).unwrap();
    // The engine reads the sources as the caller, never the metric view.
    assert_eq!(
        checked
            .tables
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "main.ref.regions",
            "main.sales.customers",
            "main.sales.orders"
        ]
    );
    // A foreign source with a mask and a row filter for the caller is
    // governed after the expansion, as a direct read of it would be.
    let region = json!({"op": "column", "name": "region"});
    let filter = json!({"op": "compare", "cmp": "=", "left": region, "right": {"op": "string", "value": "eu"}});
    let rule = ForeignRule {
        columns: vec!["id".into(), "amount".into(), "status".into()],
        row_filter: Some(serde_json::from_value(filter).unwrap()),
        column_masks: BTreeMap::from([(
            "amount".to_string(),
            serde_json::from_value(json!({"op": "number", "value": "0"})).unwrap(),
        )]),
    };
    let rules = BTreeMap::from([(engine_name("main.sales.orders").unwrap(), rule)]);
    let governed = govern(&checked.sql, &rules).unwrap();
    assert!(
        governed.contains(
            "FROM (SELECT lake_policy_source.\"id\" AS \"id\", 0 AS \"amount\", lake_policy_source.\"status\" AS \"status\" \
             FROM \"lake_main\".\"sales\".\"orders\" AS lake_policy_source WHERE lake_policy_source.\"region\" = 'eu') AS \"source\""
        ),
        "{governed}"
    );
    assert!(governed.contains("SUM(source.amount)"), "{governed}");
}
