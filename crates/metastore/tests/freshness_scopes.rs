//! The type scopes of lake_kernel::application::freshness follow from the
//! authorization model (authz/model.json): which types read which others'
//! tuples, and that a workspace is read from outside it only through the
//! caller-gated `acting`. A model change that breaks a scope fails here.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};

use lake_kernel::application::freshness::{BELOW, EVERYWHERE, LEAVES, WORKSPACE_OBJECTS};
use serde_json::Value;

const MODEL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../authz/model.json"
));

struct Model {
    types: BTreeMap<String, Value>,
}

impl Model {
    fn load() -> Self {
        let v: Value = serde_json::from_str(MODEL).unwrap();
        let types = v["type_definitions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|td| (td["type"].as_str().unwrap().to_string(), td.clone()))
            .collect();
        Model { types }
    }

    /// The directly related types of `ty#relation`: (type, userset relation).
    fn related(&self, ty: &str, relation: &str) -> Vec<(String, Option<String>)> {
        self.types[ty]["metadata"]["relations"][relation]["directly_related_user_types"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let rel = r["relation"].as_str().map(str::to_string);
                        (r["type"].as_str().unwrap().to_string(), rel)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every (relation, tupleset, computed) TTU of `ty`.
    fn ttus(&self, ty: &str) -> Vec<(String, String, String)> {
        fn walk(v: &Value, rel: &str, out: &mut Vec<(String, String, String)>) {
            if let Some(t) = v.get("tupleToUserset") {
                out.push((
                    rel.to_string(),
                    t["tupleset"]["relation"].as_str().unwrap().to_string(),
                    t["computedUserset"]["relation"]
                        .as_str()
                        .unwrap()
                        .to_string(),
                ));
            }
            for key in ["union", "intersection"] {
                for c in v[key]["child"].as_array().into_iter().flatten() {
                    walk(c, rel, out);
                }
            }
            if let Some(d) = v.get("difference") {
                walk(&d["base"], rel, out);
                walk(&d["subtract"], rel, out);
            }
        }
        let mut out = Vec::new();
        if let Some(rels) = self.types[ty]["relations"].as_object() {
            for (rel, rewrite) in rels {
                walk(rewrite, rel, &mut out);
            }
        }
        out
    }

    /// (container, reader) edges: `reader` reads `container`'s tuples
    /// through a tupleset.
    fn reads(&self) -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        for ty in self.types.keys() {
            for (_, tupleset, _) in self.ttus(ty) {
                for (container, _) in self.related(ty, &tupleset) {
                    out.insert((container, ty.clone()));
                }
            }
        }
        out
    }

    /// Types referenced as usersets (`type#relation`) by any relation.
    fn userset_types(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for ty in self.types.keys() {
            let rels = self.types[ty]["relations"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for rel in rels.keys() {
                for (t, r) in self.related(ty, rel) {
                    if r.is_some() {
                        out.entry(t).or_default().insert(ty.clone());
                    }
                }
            }
        }
        out
    }
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn workspace_objects_are_the_types_living_in_a_workspace() {
    let m = Model::load();
    let living: BTreeSet<String> = m
        .types
        .keys()
        .filter(|ty| m.related(ty, "workspace") == vec![("workspace".to_string(), None)])
        .cloned()
        .collect();
    assert_eq!(living, set(WORKSPACE_OBJECTS));
}

#[test]
fn containers_reach_exactly_the_types_below_them() {
    let m = Model::load();
    let reads = m.reads();
    let below = |container: &str| {
        let mut out = BTreeSet::new();
        let mut todo = vec![container.to_string()];
        while let Some(c) = todo.pop() {
            for (_, reader) in reads.iter().filter(|(from, _)| *from == c) {
                if out.insert(reader.clone()) {
                    todo.push(reader.clone());
                }
            }
        }
        out
    };
    for (container, types) in BELOW {
        let mut expected = set(types);
        // The metastore reads its own attached workspaces only; nothing
        // below it reads another metastore.
        expected.remove(*container);
        let mut got = below(container);
        got.remove(*container);
        assert_eq!(got, expected, "below {container}");
    }
    // Every container is in BELOW, EVERYWHERE or is the workspace.
    let containers: BTreeSet<String> = reads.iter().map(|(c, _)| c.clone()).collect();
    for c in containers {
        let scoped = BELOW.iter().any(|(b, _)| *b == c)
            || EVERYWHERE.contains(&c.as_str())
            || c == "workspace";
        assert!(scoped, "{c} is read by other types but has no scope");
    }
}

#[test]
fn leaves_are_read_by_no_other_type_and_every_type_has_a_scope() {
    let m = Model::load();
    let reads = m.reads();
    let usersets = m.userset_types();
    for leaf in LEAVES {
        assert!(m.types.contains_key(*leaf), "{leaf} is not a model type");
        assert!(
            !reads.iter().any(|(c, _)| c == leaf) && !usersets.contains_key(*leaf),
            "{leaf} is read by another type"
        );
    }
    for ty in m.types.keys() {
        let scoped = LEAVES.contains(&ty.as_str())
            || EVERYWHERE.contains(&ty.as_str())
            || BELOW.iter().any(|(c, _)| c == ty)
            || ty == "workspace";
        assert!(scoped, "{ty} has no freshness scope");
    }
    // Usersets: groups reach everyone; a workspace's members only its objects.
    for (ty, readers) in usersets {
        match ty.as_str() {
            "group" => assert!(EVERYWHERE.contains(&"group")),
            "workspace" => {
                for r in readers {
                    assert!(
                        WORKSPACE_OBJECTS.contains(&r.as_str()),
                        "{r} reads workspace#member"
                    );
                }
            }
            other => panic!("userset of {other} has no freshness scope"),
        }
    }
}

#[test]
fn outside_its_objects_a_workspace_is_read_only_through_the_caller_gated_acting() {
    let m = Model::load();
    for ty in m
        .types
        .keys()
        .filter(|t| !WORKSPACE_OBJECTS.contains(&t.as_str()))
    {
        for (rel, tupleset, computed) in m.ttus(ty) {
            if m.related(ty, &tupleset)
                .iter()
                .any(|(t, _)| t == "workspace")
            {
                assert_eq!(
                    computed, "acting",
                    "{ty}#{rel} reads a workspace's {computed}"
                );
            }
        }
    }
    // acting needs the contextual caller: a workspace's tuples change no
    // answer for calls from another workspace.
    let acting = &m.types["workspace"]["relations"]["acting"];
    let gated = acting["intersection"]["child"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["computedUserset"]["relation"] == "caller");
    assert!(gated, "workspace#acting must intersect caller: {acting}");
    // The metastore reads its attached list only in acting, which is
    // exactly that read: refreshing metastore#acting refreshes the list.
    let attached: Vec<_> = m
        .ttus("metastore")
        .into_iter()
        .filter(|(_, tupleset, _)| tupleset == "attached")
        .collect();
    assert_eq!(
        attached,
        vec![("acting".into(), "attached".into(), "acting".into())]
    );
    let rewrite = &m.types["metastore"]["relations"]["acting"];
    assert!(rewrite.get("tupleToUserset").is_some(), "{rewrite}");
    // Every other type reaches metastore#acting through a tupleset (the
    // dispatch that shares the refreshed answer), never a copy of the walk.
    for ty in m.types.keys().filter(|t| *t != "metastore") {
        for (rel, tupleset, _) in m.ttus(ty) {
            let into_attached_workspaces = m
                .related(ty, &tupleset)
                .iter()
                .any(|(t, _)| t == "workspace")
                && !WORKSPACE_OBJECTS.contains(&ty.as_str());
            if into_attached_workspaces {
                assert_ne!(tupleset, "attached", "{ty}#{rel} walks attached workspaces");
            }
        }
    }
}
