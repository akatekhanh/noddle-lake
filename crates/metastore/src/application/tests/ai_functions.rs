//! A workspace's AI function defaults over the fakes (phase 14): the
//! recording driver, MEMBER reads and WORKSPACE_ADMIN writes, validation and
//! the query gateway's read.

use std::collections::BTreeMap;

use super::ai_channel::{caller, record_principal};
use super::fakes::{Harness, harness};
use super::recording::{assert_declared, without_gate};
use super::{ext, seed};
use crate::application::authz::all_operations;
use crate::domain::ai_functions::AiFunctionDefaults;
use lake_kernel::application::AppError;
use lake_kernel::domain::{Principal, Tenant};

type Outcome = Option<Result<(), AppError>>;

pub(super) async fn drive_ai_functions(h: &Harness, op: &str, p: &Principal, ws: &str) -> Outcome {
    let s = &h.services.ai_functions;
    Some(match op {
        "getAiFunctionSettings" => s.get(p, ws).await.map(drop),
        "updateAiFunctionSettings" => s
            .update(p, ws, AiFunctionDefaults::default())
            .await
            .map(drop),
        _ => return None,
    })
}

fn dev() -> String {
    Tenant::dev().workspace_id.to_string()
}

fn workspace(h: &Harness, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    let w = mem.workspaces.iter().find(|w| w.name == name).unwrap();
    w.id.to_string()
}

fn defaults(chat: &str, tasks: &[(&str, &str)]) -> AiFunctionDefaults {
    AiFunctionDefaults {
        chat_endpoint: Some(chat.into()),
        embedding_endpoint: None,
        task_endpoints: tasks
            .iter()
            .map(|(f, e)| (f.to_string(), e.to_string()))
            .collect(),
    }
}

#[tokio::test]
async fn a_workspace_without_defaults_reads_all_unset() {
    let h = harness();
    seed(&h).await;
    let s = h
        .services
        .ai_functions
        .get(&ext("eve"), &dev())
        .await
        .unwrap();
    assert_eq!(s.defaults, AiFunctionDefaults::default());
    assert_eq!((s.updated_by, s.updated_at), (None, None));
}

// covers("AC-AI14-02")
#[tokio::test]
async fn only_a_workspace_admin_changes_the_defaults_and_every_member_reads_them() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.ai_functions;
    let set = s
        .update(
            &ext("eve"),
            &dev(),
            defaults("chat", &[("ai_similarity", "embed")]),
        )
        .await
        .unwrap();
    assert_eq!(set.updated_by.as_deref(), Some("eve"));
    assert!(set.updated_at.is_some());

    h.authz
        .denied
        .lock()
        .unwrap()
        .push("can_workspace_admin".into());
    let refused = s
        .update(&ext("bob"), &dev(), AiFunctionDefaults::default())
        .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    let read = s.get(&ext("bob"), &dev()).await.unwrap();
    assert_eq!(read, set, "the refused write changed nothing");
    assert_eq!(read.defaults.endpoint_for("ai_similarity"), Some("embed"));
    assert_eq!(read.defaults.endpoint_for("ai_translate"), Some("chat"));

    // Past the gate of the caller's workspace, MEMBER of the one asked for.
    let w2 = workspace(&h, "w2");
    let on = ("can_member".to_string(), format!("workspace:{w2}"));
    h.authz.denied_on.lock().unwrap().push(on);
    let hidden = s.get(&ext("bob"), &w2).await;
    assert!(
        matches!(hidden, Err(AppError::PermissionDenied(_))),
        "{hidden:?}"
    );
}

#[tokio::test]
async fn a_key_that_is_not_a_task_function_is_refused_by_name() {
    let h = harness();
    seed(&h).await;
    let r = h
        .services
        .ai_functions
        .update(
            &ext("eve"),
            &dev(),
            defaults("chat", &[("ai_query", "chat")]),
        )
        .await;
    match r {
        Err(AppError::InvalidParameter(m)) => {
            assert!(m.starts_with("INVALID_PARAMETER_VALUE"), "{m}");
            assert!(m.contains("ai_query"), "{m}");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_endpoint_outside_the_workspace_is_not_found_by_name() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.ai_functions;
    let r = s
        .update(
            &ext("eve"),
            &dev(),
            defaults("chat", &[("ai_mask", "nope")]),
        )
        .await;
    match r {
        Err(AppError::NotFound(_, m)) => assert!(m.contains("nope"), "{m}"),
        other => panic!("{other:?}"),
    }
    // The seeded endpoints live in the dev workspace, not in w2.
    let w2 = workspace(&h, "w2");
    let r = s.update(&ext("eve"), &w2, defaults("chat", &[])).await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
    let r = s.get(&ext("eve"), "not-a-workspace").await;
    assert!(matches!(r, Err(AppError::NotFound(..))), "{r:?}");
}

#[tokio::test]
async fn empty_names_clear_a_default_and_the_gateway_reads_the_token_workspace() {
    let h = harness();
    seed(&h).await;
    let s = &h.services.ai_functions;
    let req = AiFunctionDefaults {
        chat_endpoint: Some("chat".into()),
        embedding_endpoint: Some(String::new()),
        task_endpoints: BTreeMap::from([
            ("ai_translate".to_string(), "spare".to_string()),
            ("ai_mask".to_string(), String::new()),
        ]),
    };
    let set = s.update(&ext("eve"), &dev(), req).await.unwrap();
    assert_eq!(set.defaults.embedding_endpoint, None);
    assert_eq!(
        set.defaults.task_endpoints,
        BTreeMap::from([("ai_translate".to_string(), "spare".to_string())])
    );

    let unknown = s.for_gateway(caller("eve")).await;
    assert!(
        matches!(unknown, Err(AppError::Unauthenticated(_))),
        "{unknown:?}"
    );
    record_principal(&h, "eve");
    let calls = h.authz.take().len();
    let read = s.for_gateway(caller("eve")).await.unwrap();
    assert_eq!(read, set.defaults);
    assert_eq!(
        h.authz.take().len(),
        0,
        "no check beyond the data token ({calls})"
    );
}

/// The recording guard (P-AUTHZ-02) for this slice's operations alone.
#[tokio::test]
async fn ai_function_operations_make_exactly_their_declared_checks() {
    let h = harness();
    let ids = seed(&h).await;
    let p = ext("eve");
    let ops = all_operations().filter(|(op, _)| op.ends_with("AiFunctionSettings"));
    let mut driven = 0;
    for (op, declared) in ops {
        h.authz.take();
        let outcome = drive_ai_functions(&h, op, &p, &ids.workspace).await;
        outcome
            .expect("a driver")
            .unwrap_or_else(|e| panic!("{op}: {e:?}"));
        let calls = without_gate(op, h.authz.take());
        assert_declared(op, declared, &calls);
        driven += 1;
    }
    assert_eq!(driven, 2);
}
