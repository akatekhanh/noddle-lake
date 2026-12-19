//! Tool definitions from catalog metadata, the function call statement and
//! the privilege a refusal names.

use super::*;

fn function(browse_only: Option<bool>) -> Value {
    let mut v = json!({
        "name": "net_price", "full_name": "main.sales.net_price", "comment": "Price after tax",
        "input_params": [{"name": "price", "type_text": "DECIMAL(10,2)"}, {"name": "region", "type_text": "STRING"}],
        "data_type": "DOUBLE", "routine_body": "SQL",
        "routine_definition": "price * (SELECT 1 + rate FROM main.sales.tax WHERE r = region);"
    });
    if let Some(b) = browse_only {
        v["browse_only"] = json!(b);
    }
    v
}

#[test]
fn a_function_is_a_tool_only_with_more_than_metadata() {
    let f = FunctionDef::from_catalog(&function(Some(false))).unwrap();
    assert!(f.executable());
    assert!(
        !FunctionDef::from_catalog(&function(Some(true)))
            .unwrap()
            .executable()
    );
    assert!(
        !FunctionDef::from_catalog(&function(None))
            .unwrap()
            .executable(),
        "unknown is not executable"
    );
    let mut python = function(Some(false));
    python["routine_body"] = json!("EXTERNAL");
    assert!(!FunctionDef::from_catalog(&python).unwrap().executable());
    let t = f.tool();
    assert_eq!(t.name, "net_price");
    assert!(t.description.starts_with("Price after tax"));
    assert_eq!(t.input_schema["properties"]["price"]["type"], "number");
    assert_eq!(t.input_schema["properties"]["region"]["type"], "string");
    assert_eq!(t.input_schema["required"], json!(["price", "region"]));
    assert_eq!(t.to_json()["annotations"]["readOnlyHint"], true);
}

#[test]
fn sql_types_map_to_json_schema() {
    assert_eq!(json_type("bigint")["type"], "integer");
    assert_eq!(json_type("DECIMAL(38, 2)")["type"], "number");
    assert_eq!(json_type("boolean")["type"], "boolean");
    assert_eq!(json_type("DATE")["format"], "date");
    assert_eq!(json_type("ARRAY<INT>")["type"], "array");
    assert_eq!(json_type("STRUCT<a: INT>")["type"], "object");
    assert_eq!(json_type("VARCHAR")["type"], "string");
}

#[test]
fn a_call_binds_arguments_as_typed_parameters_never_as_text() {
    let f = FunctionDef::from_catalog(&function(Some(false))).unwrap();
    let mut args = Map::new();
    args.insert("price".into(), json!(10.5));
    args.insert("region".into(), json!("eu'; DROP TABLE x; --"));
    let (sql, params) = call_statement(&f, &args).unwrap();
    assert_eq!(
        sql,
        "SELECT (price * (SELECT 1 + rate FROM main.sales.tax WHERE r = region)) AS \"result\" FROM (SELECT :mcp_arg_0 AS \"price\", :mcp_arg_1 AS \"region\") AS mcp_args"
    );
    assert!(!sql.contains("DROP"), "values never reach the text");
    assert_eq!(params[0].value.as_deref(), Some("10.5"));
    assert_eq!(params[0].type_text, "DECIMAL(10,2)");
    assert_eq!(params[1].value.as_deref(), Some("eu'; DROP TABLE x; --"));
    args.insert("extra".into(), json!(1));
    assert!(
        call_statement(&f, &args)
            .unwrap_err()
            .contains("no parameter extra")
    );
    args.remove("extra");
    args.remove("region");
    assert!(
        call_statement(&f, &args)
            .unwrap_err()
            .contains("missing argument region")
    );
    let mut constant = function(Some(false));
    constant["input_params"] = json!([]);
    constant["routine_definition"] = json!("42");
    let f = FunctionDef::from_catalog(&constant).unwrap();
    assert_eq!(
        call_statement(&f, &Map::new()).unwrap().0,
        "SELECT (42) AS \"result\""
    );
}

#[test]
fn indexes_are_tools_of_their_own_schema_only() {
    let idx = IndexDef::from_catalog(&json!({"name": "main.docs.chunks_idx", "source_table": "main.docs.chunks", "primary_key": "id", "status": "ONLINE", "endpoint_name": "e"})).unwrap();
    assert_eq!(idx.short_in("main", "docs"), Some("chunks_idx"));
    assert_eq!(idx.short_in("main", "doc"), None);
    assert_eq!(idx.short_in("other", "docs"), None);
    let t = idx.tool("chunks_idx", 100);
    assert_eq!(t.name, "chunks_idx");
    assert!(t.description.contains("main.docs.chunks"));
    assert_eq!(t.input_schema["properties"]["num_results"]["maximum"], 100);
}

#[test]
fn the_sql_tool_offers_the_callers_warehouses_and_defaults_to_a_running_one() {
    let a = Uuid::from_u128(1);
    let b = Uuid::from_u128(2);
    let ws: Vec<Warehouse> = [
        json!({"id": a.to_string(), "name": "alpha", "kind": "sql_warehouse", "state": "stopped"}),
        json!({"id": b.to_string(), "name": "beta", "kind": "sql_warehouse", "state": "running"}),
        json!({"id": Uuid::from_u128(3).to_string(), "name": "jobs", "kind": "job_pool", "state": "running"}),
    ]
    .iter()
    .filter_map(Warehouse::from_catalog)
    .collect();
    assert_eq!(ws.len(), 2, "job pools are not warehouses");
    assert_eq!(default_warehouse(&ws).unwrap().id, b);
    let t = sql_tool(&ws, 500);
    assert_eq!(t.name, "execute_sql");
    assert_eq!(
        t.input_schema["properties"]["warehouse_id"]["enum"],
        json!([a.to_string(), b.to_string()])
    );
    assert_eq!(t.input_schema["properties"]["row_limit"]["maximum"], 500);
    assert_eq!(t.input_schema["required"], json!(["statement"]));
}

#[test]
fn refusals_name_their_privilege() {
    assert_eq!(
        privilege_named("PERMISSION_DENIED: you do not have CAN_QUERY on this serving_endpoint."),
        Some("CAN_QUERY")
    );
    assert_eq!(
        privilege_named("PERMISSION_DENIED: alice does not have SELECT on table main.a.b"),
        Some("SELECT")
    );
    assert_eq!(
        privilege_named("PERMISSION_DENIED: you need USE SCHEMA on main.a and SELECT"),
        Some("USE SCHEMA")
    );
    assert_eq!(privilege_named("nothing here"), None);
}

#[test]
fn names_follow_the_tool_name_rules() {
    assert_eq!(tool_name("odd name/é"), "odd_name__");
    assert_eq!(tool_name(&"x".repeat(200)).len(), 128);
    assert_eq!(
        Scope::Functions {
            catalog: "main".into(),
            schema: "s".into()
        }
        .label(),
        "functions/main.s"
    );
    assert_eq!(qa_tool("Sales", Some("Revenue")).name, "ask");
}
