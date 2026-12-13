//! Guards that keep the Rust code and the contracts equal (no stack needed).
//!
//! P-AUTHZ-02, route half: every route the server registers is an operation in
//! contracts/openapi.yaml#paths with the same operationId, and its x-authz
//! equals the check table the services enforce (lake-catalog's
//! application::access for the catalog, application::authz for the rest). The
//! handler half (each service makes exactly those checks) is
//! application::tests::recording::every_operation_makes_exactly_its_declared_checks.
//! Operations another component serves (`x-served-by`) are not the
//! metastore's to route.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use lake_catalog::domain::system::{GRANTABLE, SYSTEM_CATALOG};
use lake_catalog::domain::{BindingType, IsolationMode};
use lake_kernel::domain::AdminLevel;
use lake_kernel::domain::principal::SYSTEM_PRINCIPAL;
use lake_metastore::adapters::http::all_routes;
use lake_metastore::adapters::http::audit::{audited_bodies, operation_services};
use lake_metastore::adapters::http::gate::OPERATION_PRODUCTS;
use lake_metastore::application::authz::all_operations;
use lake_metastore::domain::platform_ops::staff::StaffRole;
use lake_metastore::domain::system_tables::SYSTEM_TABLES;
use lake_metastore::domain::{AclLevel, JobKind, JobStatus};
use serde_yaml::Value;

fn contract(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts")
        .join(name);
    serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_sequence()
        .map(|s| {
            s.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn registered_routes_are_exactly_the_live_openapi_operations() {
    let api = contract("openapi.yaml");
    let mut live: BTreeMap<(String, String), (String, Vec<String>)> = BTreeMap::new();
    for (path, ops) in api["paths"].as_mapping().expect("paths") {
        for (method, op) in ops.as_mapping().unwrap() {
            let (Some(path), Some(method)) = (path.as_str(), method.as_str()) else {
                continue;
            };
            if method == "parameters" || op["x-served-by"].as_str().is_some() {
                continue;
            }
            let id = op["operationId"].as_str().unwrap_or_default().to_string();
            live.insert(
                (path.to_string(), method.to_string()),
                (id, strings(&op["x-authz"])),
            );
        }
    }
    let mut checks: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (id, c) in all_operations() {
        let declared = c.iter().map(|s| s.to_string()).collect();
        assert!(
            checks.insert(*id, declared).is_none(),
            "{id} declared twice"
        );
    }
    let mut registered = BTreeSet::new();
    for r in all_routes() {
        let key = (r.path.to_string(), r.method.to_string());
        let (id, authz) = live
            .get(&key)
            .unwrap_or_else(|| panic!("route {} {} is not in openapi paths", r.method, r.path));
        assert_eq!(id, r.operation, "{} {}: operationId", r.method, r.path);
        assert_eq!(
            Some(authz),
            checks.get(r.operation),
            "{}: x-authz differs from the enforced checks",
            r.operation
        );
        registered.insert(key);
    }
    let missing: Vec<_> = live.keys().filter(|k| !registered.contains(*k)).collect();
    assert!(
        missing.is_empty(),
        "openapi operations with no route: {missing:?}"
    );
    assert_eq!(
        checks.len(),
        all_routes().count(),
        "every enforced operation has exactly one route"
    );
}

#[test]
fn job_states_and_acl_levels_match_the_business_spec() {
    let spec = contract("business-spec.yaml");
    let sm = &spec["state_machine"];
    let mut states: BTreeSet<String> =
        BTreeSet::from([sm["initial"].as_str().unwrap().to_string()]);
    for t in sm["transitions"].as_sequence().unwrap() {
        states.insert(t["from"].as_str().unwrap().into());
        states.insert(t["to"].as_str().unwrap().into());
    }
    for s in &states {
        JobStatus::parse(s).unwrap_or_else(|_| panic!("state {s} missing from the domain"));
    }
    for t in strings(&sm["terminal"]) {
        assert!(
            JobStatus::parse(&t).unwrap().is_terminal(),
            "{t} should be terminal"
        );
    }
    let job = spec["workspace_objects"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|o| o["type"] == "job")
        .unwrap();
    let levels = strings(&job["levels"]);
    let ours: Vec<String> = AclLevel::ALL.iter().map(|l| l.name().to_string()).collect();
    assert_eq!(levels, ours, "job ACL ladder");
}

#[test]
fn admin_scopes_and_bindings_match_the_business_spec() {
    let spec = contract("business-spec.yaml");
    let mut scopes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in spec["admin_scopes"].as_sequence().unwrap() {
        // A scope whose phase has not shipped yet carries `status: planned`.
        if s["status"].as_str() == Some("planned") {
            continue;
        }
        scopes.insert(s["type"].as_str().unwrap().into(), strings(&s["levels"]));
    }
    let mut ours: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // The platform scope's levels are the phase 11 staff roles.
    ours.insert(
        "platform".into(),
        StaffRole::ALL.iter().map(|r| r.as_str().into()).collect(),
    );
    for l in AdminLevel::ALL
        .into_iter()
        .filter(|l| l.scope() != "platform")
    {
        ours.entry(l.scope().into())
            .or_default()
            .push(l.name().into());
    }
    assert_eq!(scopes, ours, "admin scopes and their ladders");
    let wb = &spec["workspace_binding"];
    let modes: Vec<String> = strings(&wb["isolation_modes"]);
    for m in &modes {
        IsolationMode::parse(&m.to_ascii_uppercase())
            .unwrap_or_else(|_| panic!("isolation mode {m}"));
    }
    assert_eq!(modes.len(), 2);
    for b in strings(&wb["binding_types"]) {
        BindingType::parse(&b).unwrap_or_else(|_| panic!("binding type {b}"));
    }
}

#[test]
fn job_kinds_match_the_api() {
    let api = contract("openapi.yaml");
    let kinds = strings(&api["components"]["schemas"]["Job"]["properties"]["kind"]["enum"]);
    let ours: Vec<String> = JobKind::ALL
        .iter()
        .map(|k| k.as_str().to_string())
        .collect();
    assert_eq!(kinds, ours);
}

/// listJobs' state filter is the job state machine; Job.caller_level is the
/// job ACL ladder (plus null).
#[test]
fn job_listing_enums_match_the_domain() {
    let api = contract("openapi.yaml");
    let states: Vec<String> = JobStatus::ALL
        .iter()
        .map(|s| s.as_str().to_string())
        .collect();
    let list = &api["paths"]["/1.0/lake/jobs"]["get"];
    let param = list["parameters"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "state")
        .unwrap();
    assert_eq!(strings(&param["schema"]["enum"]), states, "state filter");
    let level = &api["components"]["schemas"]["Job"]["properties"]["caller_level"];
    let levels: Vec<String> = AclLevel::ALL.iter().map(|l| l.name().to_string()).collect();
    assert_eq!(strings(&level["enum"]), levels, "caller_level");
    let payload = &api["components"]["schemas"]["JobPayload"]["properties"];
    assert!(
        payload.as_mapping().is_some_and(|m| !m.is_empty()),
        "JobPayload names its fields"
    );
}

/// P-AGENT-01: the control plane never dials an agent. The metastore builds
/// only the server half of agent.proto and has no outbound gRPC transport.
#[test]
fn no_code_path_dials_an_agent() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let deps = manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .unwrap();
    let tonic = deps.lines().find(|l| l.starts_with("tonic =")).unwrap();
    assert!(
        !tonic.contains("channel") && !tonic.contains("transport"),
        "{tonic}"
    );
    let build = std::fs::read_to_string(root.join("build.rs")).unwrap();
    assert!(
        build.contains(".build_client(!server)"),
        "the lib's proto build must not emit a client"
    );
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // tonic's client types, not the AI platform's serving and
            // vector search endpoints (business-spec ai), which the
            // metastore records.
            for needle in [
                "Channel",
                "transport::Endpoint",
                "Endpoint::from_",
                "Endpoint::new(",
                "agent_control_client",
                "AgentControlClient",
                "/client/",
            ] {
                assert!(
                    !text.contains(needle),
                    "{} mentions {needle}",
                    path.display()
                );
            }
        }
    }
}

/// Every live operation of openapi paths the metastore serves, with its
/// first tag and whether it keeps its request body.
fn live_operations() -> BTreeMap<String, (String, bool)> {
    let api = contract("openapi.yaml");
    let mut out = BTreeMap::new();
    for (_, ops) in api["paths"].as_mapping().expect("paths") {
        for (method, op) in ops.as_mapping().unwrap() {
            if method.as_str() == Some("parameters") || op["x-served-by"].as_str().is_some() {
                continue;
            }
            let id = op["operationId"].as_str().unwrap().to_string();
            let tag = strings(&op["tags"]).first().cloned().unwrap_or_default();
            let marked = op["x-audit-request-body"].as_bool().unwrap_or(false);
            out.insert(id, (tag, marked));
        }
    }
    out
}

/// P-AUDIT-01: the operations whose request body the audit layer keeps are
/// exactly the x-audit-request-body ones.
#[test]
fn audited_request_bodies_are_exactly_the_marked_operations() {
    let marked: BTreeSet<String> = live_operations()
        .into_iter()
        .filter(|(_, (_, m))| *m)
        .map(|(id, _)| id)
        .collect();
    let ours: BTreeSet<String> = audited_bodies().map(|s| s.to_string()).collect();
    assert_eq!(
        ours.len(),
        audited_bodies().count(),
        "duplicate in AUDITED_BODIES"
    );
    assert_eq!(ours, marked);
}

/// An audit event's service is its operation's first openapi tag.
#[test]
fn audit_services_are_the_first_openapi_tags() {
    let live: BTreeMap<String, String> = live_operations()
        .into_iter()
        .map(|(id, (tag, _))| (id, tag))
        .collect();
    let ours: BTreeMap<String, String> = operation_services()
        .map(|(op, tag)| (op.to_string(), tag.to_string()))
        .collect();
    assert_eq!(
        ours.len(),
        operation_services().count(),
        "duplicate operation"
    );
    assert_eq!(ours, live);
    for r in all_routes() {
        assert!(
            ours.contains_key(r.operation),
            "{} has no service",
            r.operation
        );
    }
}

/// The product gate's table is exactly `x-product` of the live operations
/// (served here or by a gateway).
#[test]
fn operation_products_are_exactly_the_x_product_marks() {
    let api = contract("openapi.yaml");
    let mut marked = BTreeMap::new();
    for (_, ops) in api["paths"].as_mapping().expect("paths") {
        for (_, op) in ops.as_mapping().unwrap() {
            if let (Some(id), Some(product)) =
                (op["operationId"].as_str(), op["x-product"].as_str())
            {
                marked.insert(id.to_string(), product.to_string());
            }
        }
    }
    let ours: BTreeMap<String, String> = OPERATION_PRODUCTS
        .iter()
        .map(|(op, p)| (op.to_string(), p.as_str().to_string()))
        .collect();
    assert_eq!(ours.len(), OPERATION_PRODUCTS.len(), "duplicate operation");
    assert_eq!(ours, marked);
}

/// The system tables, the catalog, its owner and the grantable privileges
/// equal business-spec system_catalog.
#[test]
fn system_catalog_matches_the_business_spec() {
    let spec = contract("business-spec.yaml");
    let sc = &spec["system_catalog"];
    assert_eq!(sc["catalog"].as_str(), Some(SYSTEM_CATALOG));
    assert_eq!(sc["owner"].as_str(), Some(SYSTEM_PRINCIPAL));
    let grantable: Vec<String> = GRANTABLE.iter().map(|p| p.name().to_string()).collect();
    assert_eq!(strings(&sc["grantable"]), grantable);
    let tables = sc["tables"].as_sequence().unwrap();
    assert_eq!(tables.len(), SYSTEM_TABLES.len());
    for (t, ours) in tables.iter().zip(SYSTEM_TABLES) {
        assert_eq!(t["name"].as_str(), Some(ours.name));
        let key: Vec<String> = ours.key.iter().map(|k| k.to_string()).collect();
        assert_eq!(strings(&t["key"]), key, "{} key", ours.name);
        let cols: Vec<String> = ours.columns.iter().map(|(c, _)| c.to_string()).collect();
        assert_eq!(strings(&t["columns"]), cols, "{} columns", ours.name);
    }
    let proto = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/agent.proto"),
    )
    .unwrap();
    for t in SYSTEM_TABLES {
        for (_, ty) in t.columns {
            assert!(
                proto.contains(&format!("\"{}\"", ty.as_str())),
                "{}",
                ty.as_str()
            );
        }
    }
}

/// The UPPER_SNAKE string literals of a source file (error codes), HTTP
/// method names aside.
fn upper_literals(relative: &str) -> BTreeSet<String> {
    const METHODS: [&str; 6] = ["POST", "DELETE", "PATCH", "HEAD", "OPTIONS", "TRACE"];
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = std::fs::read_to_string(&path).unwrap();
    text.split('"')
        .skip(1)
        .step_by(2)
        .filter(|s| s.len() > 3 && s.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
        .filter(|s| !METHODS.contains(s))
        .map(String::from)
        .collect()
}

/// business-spec errors / openapi ErrorResponse.error_code: the metastore
/// renders exactly those codes, and each gateway only codes from them
/// (TEMPORARILY_UNAVAILABLE included).
#[test]
fn error_codes_match_the_api_on_every_service() {
    let api = contract("openapi.yaml");
    let codes: BTreeSet<String> =
        strings(&api["components"]["schemas"]["ErrorResponse"]["properties"]["error_code"]["enum"])
            .into_iter()
            .collect();
    assert!(codes.contains("TEMPORARILY_UNAVAILABLE"));
    let metastore = upper_literals("src/adapters/http/error.rs");
    assert_eq!(metastore, codes, "metastore error codes");
    for gateway in [
        "../query-gateway/src/adapters/http.rs",
        "../ai-gateway/src/adapters/http.rs",
    ] {
        let used = upper_literals(gateway);
        assert!(used.contains("TEMPORARILY_UNAVAILABLE"), "{gateway}");
        let unknown: Vec<_> = used.difference(&codes).collect();
        assert!(unknown.is_empty(), "{gateway} renders {unknown:?}");
    }
}

/// The support-access gate admits exactly the operations marked
/// `x-support-read: true`, and each of them is a GET (platform_operations
/// support_access).
#[test]
fn support_reads_are_exactly_the_x_support_read_marks() {
    use lake_metastore::application::platform::support_reads::SUPPORT_READ_OPERATIONS;
    let api = contract("openapi.yaml");
    let mut marked = BTreeSet::new();
    for (_, ops) in api["paths"].as_mapping().expect("paths") {
        for (method, op) in ops.as_mapping().unwrap() {
            if op["x-support-read"].as_bool() == Some(true) {
                let id = op["operationId"].as_str().unwrap();
                assert_eq!(
                    method.as_str(),
                    Some("get"),
                    "{id} is support-read but not a GET"
                );
                marked.insert(id.to_string());
            }
        }
    }
    let ours: BTreeSet<String> = SUPPORT_READ_OPERATIONS
        .iter()
        .map(|o| o.to_string())
        .collect();
    assert_eq!(
        ours.len(),
        SUPPORT_READ_OPERATIONS.len(),
        "duplicate operation"
    );
    assert_eq!(ours, marked);
}

/// The billing exception of a suspended account admits exactly the
/// operations marked `x-while-suspended: true` (business-spec tenancy
/// rules, AC-TEN-03).
#[test]
fn while_suspended_operations_are_exactly_the_x_while_suspended_marks() {
    use lake_metastore::application::platform::billing::WHILE_SUSPENDED_OPERATIONS;
    let api = contract("openapi.yaml");
    let mut marked = BTreeSet::new();
    for (_, ops) in api["paths"].as_mapping().expect("paths") {
        for (_, op) in ops.as_mapping().unwrap() {
            if op["x-while-suspended"].as_bool() == Some(true) {
                marked.insert(op["operationId"].as_str().unwrap().to_string());
            }
        }
    }
    let ours: BTreeSet<String> = WHILE_SUSPENDED_OPERATIONS
        .iter()
        .map(|o| o.to_string())
        .collect();
    assert_eq!(
        ours.len(),
        WHILE_SUSPENDED_OPERATIONS.len(),
        "duplicate operation"
    );
    assert_eq!(ours, marked);
}
