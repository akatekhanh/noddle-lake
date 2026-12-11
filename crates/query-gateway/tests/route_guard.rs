//! The gateway serves exactly the openapi operations marked
//! `x-served-by: query_gateway` (architecture.yaml rollout.phase_2). While
//! the phase-2 block still sits under `x-planned-operations`, the planned
//! operations count too; once it moves into `paths`, those do.

use lake_query_gateway::adapters::http::ROUTES;
use serde_yaml::Value;
use std::collections::BTreeSet;

fn served_by_gateway(section: &Value) -> BTreeSet<(String, String)> {
    let mut ops = BTreeSet::new();
    let Some(paths) = section.as_mapping() else {
        return ops;
    };
    for (path, item) in paths {
        let (Some(path), Some(item)) = (path.as_str(), item.as_mapping()) else {
            continue;
        };
        for (method, op) in item {
            if op["x-served-by"].as_str() == Some("query_gateway") {
                let method = method.as_str().unwrap_or_default().to_ascii_uppercase();
                ops.insert((method, format!("/api{path}")));
            }
        }
    }
    ops
}

#[test]
fn routes_equal_the_operations_served_by_the_gateway() {
    let text = include_str!("../../../contracts/openapi.yaml");
    let spec: Value = serde_yaml::from_str(text).expect("openapi parses");
    let mut declared = served_by_gateway(&spec["paths"]);
    declared.extend(served_by_gateway(&spec["x-planned-operations"]));
    let routes: BTreeSet<(String, String)> = ROUTES
        .iter()
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .collect();
    assert!(
        !declared.is_empty(),
        "openapi names no query_gateway operation"
    );
    assert_eq!(routes, declared);
}
