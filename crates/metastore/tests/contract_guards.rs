//! Guards that keep the Rust code and the contracts equal (no stack needed).
//!
//! P-AUTHZ-02, route half: every route the server registers is an operation in
//! contracts/openapi.yaml#paths with the same operationId, and its x-authz
//! equals the check table the services enforce (application::authz). The
//! handler half (each service makes exactly those checks) is
//! application::tests::recording::every_operation_makes_exactly_its_declared_checks.
//! Operations another component serves (`x-served-by`) are not the
//! metastore's to route.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use lake_metastore::adapters::http::ROUTES;
use lake_metastore::application::authz::OPERATION_CHECKS;
use lake_metastore::domain::{
    AclLevel, AdminLevel, BindingType, IsolationMode, JobKind, JobStatus, Privilege, SecurableKind,
};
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
    let checks: BTreeMap<&str, Vec<String>> = OPERATION_CHECKS
        .iter()
        .map(|(id, c)| (*id, c.iter().map(|s| s.to_string()).collect()))
        .collect();
    let mut registered = BTreeSet::new();
    for r in ROUTES {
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
        ROUTES.len(),
        "every enforced operation has exactly one route"
    );
}

#[test]
fn privilege_matrix_matches_the_business_spec() {
    let spec = contract("business-spec.yaml");
    let privileges = spec["privileges"].as_sequence().unwrap();
    assert_eq!(privileges.len(), Privilege::ALL.len(), "privilege count");
    for p in privileges {
        let name = p["name"].as_str().unwrap();
        let ours =
            Privilege::parse(name).unwrap_or_else(|_| panic!("{name} missing from the domain"));
        assert_eq!(ours.name(), name);
        let applies: BTreeSet<String> = strings(&p["applies_to"]).into_iter().collect();
        let ours_applies: BTreeSet<String> = ours
            .applies_to()
            .iter()
            .map(|k| k.as_str().to_string())
            .collect();
        assert_eq!(applies, ours_applies, "{name}.applies_to");
        let requires: BTreeSet<String> = strings(&p["requires"]).into_iter().collect();
        let ours_requires: BTreeSet<String> = ours
            .requires()
            .iter()
            .map(|r| r.name().to_string())
            .collect();
        assert_eq!(requires, ours_requires, "{name}.requires");
        let excludes: BTreeSet<String> = strings(&p["excludes"]).into_iter().collect();
        let ours_excludes: BTreeSet<String> = ours
            .excludes()
            .iter()
            .map(|r| r.name().to_string())
            .collect();
        assert_eq!(excludes, ours_excludes, "{name}.excludes");
    }
    let types: BTreeSet<String> = spec["securables"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|s| s["type"].as_str().unwrap().to_string())
        .collect();
    let ours: BTreeSet<String> = SecurableKind::ALL
        .iter()
        .map(|k| k.as_str().to_string())
        .collect();
    assert_eq!(types, ours, "securable types");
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
        scopes.insert(s["type"].as_str().unwrap().into(), strings(&s["levels"]));
    }
    let mut ours: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in AdminLevel::ALL {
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
            for needle in [
                "Channel",
                "Endpoint",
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
