//! The metadata an assistant prompt is grounded in, read from the
//! catalog's answers. Only names, types, table kinds, comments and metric
//! view fields are kept: a TableInfo's properties, storage location, owner
//! and anything else are dropped here, so no row value (a property holding
//! statistics, a sample) can reach a prompt.

use serde_json::Value;

use super::refs::{qualify, table_refs};
use super::{AssistantBody, Mode};

/// Most tables in one prompt.
pub const MAX_TABLES: usize = 30;
/// Most tables listed from the editor's schema.
pub const MAX_LISTED: u32 = 25;
/// Most columns per table, and characters per comment.
pub const MAX_COLUMNS: usize = 200;
pub const MAX_COMMENT: usize = 300;

/// One column: name, type and comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnMeta {
    pub name: String,
    pub type_text: String,
    pub comment: Option<String>,
}

/// A dimension or measure of a metric view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldMeta {
    pub name: String,
    pub expr: String,
    pub comment: Option<String>,
}

/// A metric view's definition, as far as writing queries over it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetricMeta {
    /// The source table, when it is one (a SELECT source is left out).
    pub source: Option<String>,
    pub dimensions: Vec<FieldMeta>,
    pub measures: Vec<FieldMeta>,
}

/// One table, view or metric view the caller may browse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableMeta {
    /// `catalog.schema.table`.
    pub full_name: String,
    /// The catalog's table_type (MANAGED, EXTERNAL, VIEW, METRIC_VIEW...).
    pub table_type: String,
    pub comment: Option<String>,
    pub columns: Vec<ColumnMeta>,
    pub metric: Option<MetricMeta>,
}

impl TableMeta {
    pub fn is_metric_view(&self) -> bool {
        self.table_type == "METRIC_VIEW"
    }
}

/// `text` on one line, at most `max` characters; None when blank.
pub fn clip(text: Option<&str>, max: usize) -> Option<String> {
    let one_line = text?.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    if one_line.chars().count() <= max {
        return Some(one_line);
    }
    Some(format!(
        "{}...",
        one_line.chars().take(max).collect::<String>()
    ))
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// The kept part of a TableInfo; None without a name.
pub fn table_meta(info: &Value) -> Option<TableMeta> {
    let full_name = text(info, "full_name").or_else(|| {
        Some(format!(
            "{}.{}.{}",
            text(info, "catalog_name")?,
            text(info, "schema_name")?,
            text(info, "name")?
        ))
    })?;
    let columns = info
        .get("columns")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .filter_map(|c| {
                    Some(ColumnMeta {
                        name: text(c, "name")?,
                        type_text: text(c, "type_text")
                            .or_else(|| text(c, "type_name"))
                            .unwrap_or_else(|| "UNKNOWN".into()),
                        comment: clip(c.get("comment").and_then(Value::as_str), MAX_COMMENT),
                    })
                })
                .take(MAX_COLUMNS)
                .collect()
        })
        .unwrap_or_default();
    Some(TableMeta {
        full_name,
        table_type: text(info, "table_type").unwrap_or_else(|| "TABLE".into()),
        comment: clip(info.get("comment").and_then(Value::as_str), MAX_COMMENT),
        columns,
        metric: None,
    })
}

fn fields(spec: &Value, key: &str) -> Vec<FieldMeta> {
    spec.get(key)
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .filter_map(|f| {
                    Some(FieldMeta {
                        name: text(f, "name")?,
                        expr: clip(f.get("expr").and_then(Value::as_str), MAX_COMMENT)?,
                        comment: clip(f.get("comment").and_then(Value::as_str), MAX_COMMENT),
                    })
                })
                .take(MAX_COLUMNS)
                .collect()
        })
        .unwrap_or_default()
}

/// The kept part of a MetricView (its parsed `spec`); its filter and a
/// SELECT source are left out.
pub fn metric_meta(view: &Value) -> Option<MetricMeta> {
    let spec = view.get("spec")?;
    let source = text(spec, "source").filter(|s| {
        let words = s.split('.').count();
        words == 3 && !s.contains(char::is_whitespace)
    });
    Some(MetricMeta {
        source,
        dimensions: fields(spec, "dimensions"),
        measures: fields(spec, "measures"),
    })
}

/// Which names to look up, in order: the tables the caller pointed at,
/// those the editor's SQL reads, deduplicated and capped.
pub fn wanted(body: &AssistantBody) -> Vec<String> {
    let defaults = body.context.defaults();
    let mut out: Vec<String> = Vec::new();
    let mut add = |name: String| {
        if out.len() < MAX_TABLES && !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    };
    for t in &body.context.tables {
        let parts: Vec<String> = t.split('.').map(String::from).collect();
        if let Some(name) = qualify(&parts, defaults) {
            add(name);
        }
    }
    if let Some(sql) = body.sql.as_deref() {
        for parts in table_refs(sql) {
            if let Some(name) = qualify(&parts, defaults) {
                add(name);
            }
        }
    }
    out
}

/// Whether to list the editor's schema too: for questions (generate,
/// chat) that name few tables themselves.
pub fn lists_schema(body: &AssistantBody, named: usize) -> bool {
    matches!(body.mode, Mode::Generate | Mode::Chat)
        && named < 3
        && body.context.defaults().is_some()
}

/// Grounded tables `sql` reads (full names as grounded).
pub fn used_by(sql: &str, body: &AssistantBody, grounded: &[TableMeta]) -> Vec<String> {
    let defaults = body.context.defaults();
    let mut used: Vec<String> = Vec::new();
    for parts in table_refs(sql) {
        let Some(name) = qualify(&parts, defaults) else {
            continue;
        };
        if let Some(t) = grounded
            .iter()
            .find(|t| t.full_name.eq_ignore_ascii_case(&name))
            && !used.contains(&t.full_name)
        {
            used.push(t.full_name.clone());
        }
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_names_types_and_comments_only() {
        let info = json!({
            "name": "orders", "catalog_name": "main", "schema_name": "sales",
            "table_type": "MANAGED", "comment": "Orders\nplaced online", "owner": "ann",
            "storage_location": "s3://bucket/secret-path",
            "properties": {"sample": "ROW-VALUE-alice@example.test", "stats.max": "ROW-VALUE-99"},
            "columns": [
                {"name": "id", "type_text": "BIGINT", "comment": ""},
                {"name": "email", "type_name": "STRING", "comment": "Buyer", "type_json": "{\"x\":1}"},
                {"type_text": "INT"}
            ]
        });
        let t = table_meta(&info).unwrap();
        assert_eq!(t.full_name, "main.sales.orders");
        assert_eq!(t.comment.as_deref(), Some("Orders placed online"));
        assert_eq!(t.columns.len(), 2, "a column without a name is dropped");
        assert_eq!(t.columns[1].type_text, "STRING");
        assert_eq!(t.columns[0].comment, None);
        let debug = format!("{t:?}");
        assert!(!debug.contains("ROW-VALUE") && !debug.contains("s3://") && !debug.contains("ann"));
    }

    #[test]
    fn reads_a_metric_views_fields_without_its_filter() {
        let view = json!({"spec": {
            "version": "1", "source": "main.sales.orders", "filter": "region = 'ROW-VALUE-eu'",
            "dimensions": [{"name": "month", "expr": "date_trunc('month', ts)"}],
            "measures": [{"name": "revenue", "expr": "SUM(amount)", "comment": "Gross"}]
        }});
        let m = metric_meta(&view).unwrap();
        assert_eq!(m.source.as_deref(), Some("main.sales.orders"));
        assert_eq!(m.measures[0].comment.as_deref(), Some("Gross"));
        assert!(!format!("{m:?}").contains("ROW-VALUE"));
        let select =
            json!({"spec": {"source": "SELECT * FROM a.b.c", "dimensions": [], "measures": []}});
        assert_eq!(metric_meta(&select).unwrap().source, None);
    }

    #[test]
    fn wants_named_then_read_tables_once() {
        let body: AssistantBody = serde_json::from_value(json!({
            "mode": "explain", "sql": "select * from orders join main.sales.Orders using (id) join hr.people p",
            "context": {"catalog": "main", "schema": "sales", "tables": ["main.sales.customers", "bad"]}
        }))
        .unwrap();
        assert_eq!(
            wanted(&body),
            [
                "main.sales.customers",
                "main.sales.bad",
                "main.sales.orders",
                "main.hr.people"
            ]
        );
        assert!(!lists_schema(&body, 0), "explain reads what the SQL names");
        let grounded = vec![table_meta(&json!({"full_name": "main.sales.orders"})).unwrap()];
        assert_eq!(
            used_by("select 1 from Orders", &body, &grounded),
            ["main.sales.orders"]
        );
        assert_eq!(clip(Some(&"x".repeat(5)), 3).as_deref(), Some("xxx..."));
    }
}
