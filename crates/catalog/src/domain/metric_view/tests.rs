use super::*;

const GOOD: &str = r#"
version: 0.1
source: main.sales.orders
filter: source.status <> 'cancelled'
joins:
  - name: customers
    source: main.sales.customers
    on: source.customer_id = customers.id
    joins:
      - name: regions
        source: main.ref.regions
        using: [region_id]
dimensions:
  - name: region
    expr: regions.name
    comment: Sales region
    synonyms: [area, territory]
  - name: order_month
    expr: date_trunc('month', source.ordered_at)
measures:
  - name: revenue
    expr: SUM(source.amount)
    comment: Gross revenue
    format: currency:USD
  - name: orders
    expr: COUNT(DISTINCT source.id)
  - name: avg_ticket
    expr: SUM(source.amount) / NULLIF(COUNT(*), 0)
    format: number
"#;

fn problems(yaml: &str) -> Vec<Problem> {
    validate(yaml).expect_err("expected problems")
}

fn paths(yaml: &str) -> Vec<String> {
    problems(yaml).into_iter().map(|p| p.path).collect()
}

// covers("AC-AI15-01")
#[test]
fn a_star_and_snowflake_definition_parses_with_its_sources() {
    let v = validate(GOOD).unwrap();
    assert_eq!(v.spec.version, "0.1");
    assert_eq!(v.spec.dimensions.len(), 2);
    assert_eq!(v.spec.measures[0].format.as_deref(), Some("currency:USD"));
    assert_eq!(
        v.spec.joins[0].on.as_deref(),
        Some("source.customer_id = customers.id")
    );
    assert_eq!(
        v.spec.joins[0].joins[0].using,
        vec!["region_id".to_string()]
    );
    assert_eq!(
        v.sources,
        vec![
            "main.ref.regions".to_string(),
            "main.sales.customers".to_string(),
            "main.sales.orders".to_string()
        ]
    );
    let names: Vec<&str> = v
        .spec
        .flat_joins()
        .iter()
        .map(|j| j.name.as_str())
        .collect();
    assert_eq!(names, ["customers", "regions"]);
}

// covers("AC-AI15-01")
#[test]
fn aggregates_belong_to_measures_only() {
    let yaml = r"
version: 0.1
source: c.s.t
dimensions:
  - { name: total, expr: SUM(x) }
measures:
  - { name: plain, expr: x + 1 }
  - { name: ranked, expr: 'SUM(x) OVER ()' }
";
    let p = problems(yaml);
    assert!(
        p.iter()
            .any(|p| p.path == "dimensions[0].expr" && p.message.contains("SUM"))
    );
    assert!(
        p.iter()
            .any(|p| p.path == "measures[0].expr" && p.message.contains("aggregates"))
    );
    assert!(
        p.iter()
            .any(|p| p.path == "measures[1].expr" && p.message.contains("window"))
    );
}

// covers("AC-AI15-01")
#[test]
fn names_are_identifiers_and_unique_across_fields_and_joins() {
    let yaml = r"
version: 0.1
source: c.s.t
joins:
  - { name: source, source: c.s.u, using: [id] }
  - { name: dup, source: c.s.u, using: [id] }
dimensions:
  - { name: dup, expr: x }
  - { name: 9lives, expr: x }
measures:
  - { name: Dup, expr: COUNT(*) }
";
    let p = paths(yaml);
    assert!(p.contains(&"joins[0].name".to_string()), "{p:?}");
    assert!(p.contains(&"dimensions[0].name".to_string()), "{p:?}");
    assert!(p.contains(&"dimensions[1].name".to_string()), "{p:?}");
    assert!(p.contains(&"measures[0].name".to_string()), "{p:?}");
}

// covers("AC-AI15-01")
#[test]
fn joins_reference_declared_names_and_take_one_condition() {
    let yaml = r"
version: 0.1
source: c.s.t
joins:
  - { name: a, source: c.s.u, on: source.id = b.id }
  - { name: b, source: c.s.v, on: source.id = b.id, using: [id] }
  - { name: c, source: c.s.w }
dimensions:
  - { name: d, expr: nowhere.col }
measures:
  - { name: m, expr: COUNT(*) }
";
    let p = problems(yaml);
    // b is declared (a later join), so a's condition is fine.
    assert!(!p.iter().any(|p| p.path == "joins[0].on"), "{p:?}");
    assert!(p.iter().any(|p| p.path == "joins[1]"));
    assert!(p.iter().any(|p| p.path == "joins[2]"));
    assert!(
        p.iter()
            .any(|p| p.path == "dimensions[0].expr" && p.message.contains("nowhere"))
    );
}

// covers("AC-AI15-01")
#[test]
fn sources_are_three_part_names_or_one_select_over_three_part_names() {
    let sql = r"
version: 0.1
source: |
  WITH recent AS (SELECT * FROM main.sales.orders WHERE ordered_at > DATE '2026-01-01')
  SELECT r.*, c.segment FROM recent AS r JOIN main.sales.customers AS c ON r.customer_id = c.id
measures:
  - { name: m, expr: COUNT(*) }
";
    let v = validate(sql).unwrap();
    assert_eq!(v.sources, ["main.sales.customers", "main.sales.orders"]);
    let bad = r"
version: 0.1
source: SELECT * FROM orders JOIN read_parquet('s3://x') ON true
joins:
  - { name: j, source: sales.customers, using: [id] }
measures:
  - { name: m, expr: COUNT(*) }
";
    let p = problems(bad);
    assert_eq!(p.iter().filter(|p| p.path == "source").count(), 2, "{p:?}");
    assert!(p.iter().any(|p| p.path == "joins[0].source"));
    assert!(
        problems(
            "version: 0.1\nsource: 'DELETE FROM c.s.t'\nmeasures: [{name: m, expr: COUNT(*)}]"
        )
        .iter()
        .any(|p| p.path == "source")
    );
}

// covers("AC-AI15-01")
#[test]
fn the_document_itself_is_checked() {
    assert_eq!(paths("source: [")[0], "");
    assert_eq!(
        paths("version: 0.1\nsource: c.s.t\nextra: 1\nmeasures: []")[0],
        ""
    );
    let p = paths("version: 7\nsource: c.s.t\nmeasures: []");
    assert!(p.contains(&"version".to_string()) && p.contains(&"measures".to_string()));
    let p = problems(
        "version: 0.1\nsource: c.s.t\nmeasures: [{name: m, expr: COUNT(*), format: euros}]",
    );
    assert_eq!(p[0].path, "measures[0].format");
    assert_eq!(
        p[0].to_error_message(),
        "INVALID_PARAMETER_VALUE: measures[0].format: format must be number, percent or currency:<ISO 4217 code>"
    );
    let p = paths(
        "version: 0.1\nsource: c.s.t\nfilter: 'a = 1 OR'\nmeasures: [{name: m, expr: 'SUM(x) x'}]",
    );
    assert!(p.contains(&"filter".to_string()) && p.contains(&"measures[0].expr".to_string()));
    let p = paths(
        "version: 0.1\nsource: c.s.t\nfilter: 'id IN (SELECT id FROM c.s.u)'\nmeasures: [{name: m, expr: 'MEASURE(m)'}]",
    );
    assert!(p.contains(&"filter".to_string()) && p.contains(&"measures[0].expr".to_string()));
}

#[test]
fn canonical_names_fold_unquoted_parts() {
    assert_eq!(
        canonical_table("Main.\"Sales\".orders"),
        Some([
            "main".to_string(),
            "Sales".to_string(),
            "orders".to_string()
        ])
    );
    assert_eq!(canonical_table("a.b"), None);
    assert_eq!(canonical_table("a.b.c d"), None);
    assert!(is_sql_source("  select 1") && is_sql_source("WITH x AS (SELECT 1) SELECT 1"));
    assert!(!is_sql_source("main.sales.selected"));
}
