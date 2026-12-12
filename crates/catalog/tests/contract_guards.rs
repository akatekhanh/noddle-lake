//! Guards that keep the catalog equal to the contracts (no stack needed):
//! the privilege matrix, the securable registry (one descriptor per
//! business-spec securable type, its privileges, and its type in
//! authz/model.fga), and the access paths of
//! architecture.yaml code_structure.catalog_access.

#![cfg(test)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use lake_catalog::domain::access::{AccessPath, AccessRequest, Engine, decide};
use lake_catalog::domain::descriptor::DESCRIPTORS;
use lake_catalog::domain::{Privilege, SecurableKind};
use serde_yaml::Value;

fn repo_file(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    std::fs::read_to_string(&path).unwrap()
}

fn contract(name: &str) -> Value {
    serde_yaml::from_str(&repo_file(&format!("contracts/{name}"))).unwrap()
}

/// Entries marked `status: planned` belong to a phase that has not shipped;
/// the guards compare only live entries (and live securable types).
fn live(v: &Value) -> bool {
    v["status"].as_str() != Some("planned")
}

fn live_seq(spec: &Value, key: &str) -> Vec<Value> {
    spec[key]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|v| live(v))
        .cloned()
        .collect()
}

fn live_types(spec: &Value) -> BTreeSet<String> {
    live_seq(spec, "securables")
        .iter()
        .map(|s| s["type"].as_str().unwrap().to_string())
        .collect()
}

fn applies_live(p: &Value, types: &BTreeSet<String>) -> BTreeSet<String> {
    strings(&p["applies_to"])
        .into_iter()
        .filter(|t| types.contains(t))
        .collect()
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
fn privilege_matrix_matches_the_business_spec() {
    let spec = contract("business-spec.yaml");
    let privileges = live_seq(&spec, "privileges");
    let live_kinds = live_types(&spec);
    assert_eq!(privileges.len(), Privilege::ALL.len(), "privilege count");
    for p in &privileges {
        let name = p["name"].as_str().unwrap();
        let ours =
            Privilege::parse(name).unwrap_or_else(|_| panic!("{name} missing from the domain"));
        assert_eq!(ours.name(), name);
        let applies = applies_live(p, &live_kinds);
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
    let types = live_kinds;
    let ours: BTreeSet<String> = SecurableKind::ALL
        .iter()
        .map(|k| k.as_str().to_string())
        .collect();
    assert_eq!(types, ours, "securable types");
}

/// code_structure.catalog_access.securable_kinds: one descriptor per
/// business-spec securable type, with its parent and exactly the privileges
/// whose applies_to names it.
#[test]
fn descriptors_equal_the_business_spec_securables() {
    let spec = contract("business-spec.yaml");
    let securables = live_seq(&spec, "securables");
    assert_eq!(securables.len(), DESCRIPTORS.len(), "securable count");
    for (s, d) in securables.iter().zip(DESCRIPTORS) {
        assert_eq!(s["type"].as_str(), Some(d.kind.as_str()), "type order");
        assert_eq!(
            s["parent"].as_str(),
            Some(d.parent_name()),
            "{} parent",
            d.kind.as_str()
        );
    }
    for d in DESCRIPTORS {
        let mut expected = BTreeSet::new();
        for p in live_seq(&spec, "privileges") {
            if strings(&p["applies_to"])
                .iter()
                .any(|t| t == d.kind.as_str())
            {
                expected.insert(p["name"].as_str().unwrap().to_string());
            }
        }
        let ours: BTreeSet<String> = d.privileges.iter().map(|p| p.name().to_string()).collect();
        assert_eq!(ours, expected, "{} privileges", d.kind.as_str());
        assert_eq!(
            ours.len(),
            d.privileges.len(),
            "{} lists a privilege twice",
            d.kind.as_str()
        );
    }
}

/// The object types `type <name>` declares in authz/model.fga.
fn model_types() -> BTreeSet<String> {
    repo_file("authz/model.fga")
        .lines()
        .filter_map(|l| l.trim().strip_prefix("type "))
        .map(|t| t.trim().to_string())
        .collect()
}

#[test]
fn every_descriptor_type_is_in_the_authorization_model() {
    let types = model_types();
    let mut served = 0;
    for d in DESCRIPTORS {
        let Some(authz) = d.authz_type else {
            continue;
        };
        served += 1;
        assert_eq!(
            authz.as_str(),
            d.kind.as_str(),
            "{} authz type",
            d.kind.as_str()
        );
        assert!(
            types.contains(authz.as_str()),
            "{} is not a type of authz/model.fga",
            authz.as_str()
        );
    }
    assert!(served > 0, "no securable type is served");
}

/// Every catalog_access path of the contract is a variant of AccessPath, and
/// every variant belongs to a contract path (creation aside).
#[test]
fn access_paths_cover_the_contract() {
    let arch = contract("architecture.yaml");
    let contract_ids: BTreeSet<String> = arch["code_structure"]["catalog_access"]["paths"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect();
    let variants = [
        AccessPath::BrowseMetadata,
        AccessPath::UseContainer,
        AccessPath::ReadTable,
        AccessPath::WriteTable,
        AccessPath::ExternalEngineCredentials { write: false },
        AccessPath::ReadVolume,
        AccessPath::WriteVolume,
        AccessPath::PathFiles,
        AccessPath::ExecuteFunction,
        AccessPath::ExecuteModel,
        AccessPath::UseConnection,
        AccessPath::Manage,
        AccessPath::Create(SecurableKind::Table),
    ];
    let ours: BTreeSet<String> = variants
        .iter()
        .filter_map(|v| v.contract_id().map(String::from))
        .collect();
    assert_eq!(ours, contract_ids);
}

/// Each phase-9 path decides on exactly the types it names
/// (architecture.yaml catalog_access) and refuses every other type.
#[test]
fn phase_nine_paths_decide_on_their_types_only() {
    use SecurableKind as K;
    let cases = [
        (AccessPath::ReadVolume, vec![K::Volume]),
        (AccessPath::WriteVolume, vec![K::Volume]),
        (
            AccessPath::PathFiles,
            vec![K::StorageCredential, K::ExternalLocation],
        ),
        (AccessPath::ExecuteFunction, vec![K::Function]),
        (AccessPath::ExecuteModel, vec![K::RegisteredModel]),
        (AccessPath::UseConnection, vec![K::Connection]),
    ];
    for (path, kinds) in cases {
        for securable in SecurableKind::ALL {
            let request = AccessRequest {
                path,
                securable,
                engine: Engine::Internal,
            };
            assert_eq!(
                decide(&request).is_ok(),
                kinds.contains(&securable),
                "{path:?} on {}",
                securable.as_str()
            );
        }
    }
    let p = Privilege::parse("SELECT").unwrap();
    assert_eq!(p.name(), "SELECT");
}
