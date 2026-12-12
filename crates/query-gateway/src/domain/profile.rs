//! A statement's profile (openapi StatementProfile): DuckDB's JSON profiling
//! output mapped to a flat operator list in pre-order, each operator naming
//! its parent. M2: it stays in the data plane (business-spec insights).
//!
//! DuckDB reports operator timing in seconds and cardinality per operator;
//! buffer memory, temp-directory spill and bytes read are query-wide, so they
//! land on the root operator. Numbers may arrive as JSON numbers or numeric
//! strings depending on the DuckDB version; anything else counts as zero.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One operator of a profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Operator {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub rows: i64,
    pub time_ms: f64,
    pub memory_bytes: i64,
    pub spill_bytes: i64,
}

/// What a profile says about the whole query.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub operators: Vec<Operator>,
    pub bytes_read: Option<i64>,
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn int(node: &Value, key: &str) -> Option<i64> {
    node.get(key).and_then(number).map(|n| n as i64)
}

fn name_of(node: &Value) -> String {
    ["operator_name", "operator_type", "name"]
        .iter()
        .filter_map(|k| node.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("OPERATOR")
        .to_string()
}

/// Map DuckDB's JSON profile (`enable_profiling = 'json'`).
pub fn map(root: &Value) -> Profile {
    let mut operators = Vec::new();
    let mut stack: Vec<(&Value, Option<u32>)> = children(root)
        .iter()
        .rev()
        .map(|child| (child, None))
        .collect();
    while let Some((node, parent_id)) = stack.pop() {
        let id = u32::try_from(operators.len()).unwrap_or(u32::MAX);
        operators.push(Operator {
            id,
            parent_id,
            name: name_of(node),
            rows: int(node, "operator_cardinality").unwrap_or(0),
            time_ms: node
                .get("operator_timing")
                .and_then(number)
                .map_or(0.0, |s| s * 1000.0),
            memory_bytes: int(node, "system_peak_buffer_memory").unwrap_or(0),
            spill_bytes: int(node, "system_peak_temp_dir_size").unwrap_or(0),
        });
        for child in children(node).iter().rev() {
            stack.push((child, Some(id)));
        }
    }
    if let Some(first) = operators.first_mut() {
        first.memory_bytes = first
            .memory_bytes
            .max(int(root, "system_peak_buffer_memory").unwrap_or(0));
        first.spill_bytes = first
            .spill_bytes
            .max(int(root, "system_peak_temp_dir_size").unwrap_or(0));
    }
    Profile {
        operators,
        bytes_read: int(root, "total_bytes_read"),
    }
}

fn children(node: &Value) -> &[Value] {
    node.get("children")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flattens_the_tree_in_pre_order_with_parents() {
        let root = json!({
            "latency": 0.01,
            "total_bytes_read": 4096,
            "system_peak_buffer_memory": "2048",
            "system_peak_temp_dir_size": 512,
            "children": [{
                "operator_name": "PROJECTION",
                "operator_timing": 0.002,
                "operator_cardinality": 10,
                "children": [
                    {"operator_type": "HASH_GROUP_BY", "operator_timing": 0.5, "operator_cardinality": 10,
                     "children": [{"operator_name": "TABLE_SCAN", "operator_timing": "0.25", "operator_cardinality": 1000}]},
                    {"operator_name": " ", "children": []}
                ]
            }]
        });
        let p = map(&root);
        let names: Vec<_> = p.operators.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(
            names,
            ["PROJECTION", "HASH_GROUP_BY", "TABLE_SCAN", "OPERATOR"]
        );
        let parents: Vec<_> = p.operators.iter().map(|o| o.parent_id).collect();
        assert_eq!(parents, [None, Some(0), Some(1), Some(0)]);
        assert_eq!(p.operators[2].rows, 1000);
        assert!((p.operators[1].time_ms - 500.0).abs() < 1e-9);
        assert!((p.operators[2].time_ms - 250.0).abs() < 1e-9);
        assert_eq!(p.operators[0].memory_bytes, 2048);
        assert_eq!(p.operators[0].spill_bytes, 512);
        assert_eq!(p.bytes_read, Some(4096));
    }

    #[test]
    fn an_empty_or_odd_profile_maps_to_nothing() {
        assert_eq!(map(&json!({})), Profile::default());
        assert_eq!(map(&json!({"children": "no"})).operators.len(), 0);
    }
}
