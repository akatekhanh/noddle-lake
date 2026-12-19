use serde_json::{Value, json};

use super::*;

pub(crate) fn sample() -> Value {
    json!({
        "title": " Sales ",
        "datasets": [{
            "name": "orders",
            "sql": "SELECT region, day, amount FROM c.s.orders WHERE day >= :since",
            "parameters": [{ "name": "since", "type": "date", "default": "2026-01-01" }]
        }],
        "pages": [{
            "id": "p1",
            "title": "Overview",
            "widgets": [
                { "id": "w1", "type": "bar", "dataset": "orders",
                  "encodings": { "x": "region", "y": ["amount"], "agg": "sum" },
                  "position": { "x": 0, "y": 0, "w": 6, "h": 4 } },
                { "id": "w2", "type": "text", "text": "Notes",
                  "position": { "x": 6, "y": 0, "w": 6, "h": 2 } }
            ]
        }],
        "filters": [
            { "id": "region", "kind": "field", "column": "region", "datasets": ["orders"] },
            { "id": "since", "kind": "parameter", "parameter": "since", "datasets": ["orders"] }
        ],
        "refresh": { "cron": "0 6 * * *", "timezone": "UTC" }
    })
}

fn refused(patch: impl FnOnce(&mut Value)) -> String {
    let mut raw = sample();
    patch(&mut raw);
    match Definition::parse(raw) {
        Err(DomainError::Invalid(m)) => m,
        other => panic!("expected INVALID_PARAMETER_VALUE, got {other:?}"),
    }
}

#[test]
fn a_valid_definition_parses_and_round_trips() {
    let d = Definition::parse(sample()).unwrap();
    assert_eq!(d.title, "Sales");
    assert_eq!(d.datasets[0].parameters[0].ty, ParamType::Date);
    assert_eq!(d.pages[0].widgets[0].encodings.agg, Agg::Sum);
    assert_eq!(d.refresh.as_ref().unwrap().timezone, "UTC");
    let again = Definition::parse(serde_json::to_value(&d).unwrap()).unwrap();
    assert_eq!(again, d);
}

#[test]
fn names_must_be_identifiers() {
    for bad in ["1x", "a-b", "a b", "a\"b", "", &"x".repeat(65)] {
        assert!(!is_identifier(bad), "{bad:?}");
    }
    for good in ["_a", "region", "A1_b"] {
        assert!(is_identifier(good), "{good:?}");
    }
    let m = refused(|r| r["filters"][0]["column"] = json!("region\" OR 1=1 --"));
    assert!(m.contains("identifier"), "{m}");
    let m = refused(|r| r["datasets"][0]["parameters"][0]["name"] = json!("x;drop"));
    assert!(m.contains("identifier"), "{m}");
}

#[test]
fn references_must_resolve() {
    let m = refused(|r| r["pages"][0]["widgets"][0]["dataset"] = json!("nope"));
    assert!(m.contains("not a dataset"), "{m}");
    let m = refused(|r| r["filters"][1]["parameter"] = json!("until"));
    assert!(m.contains("declares no parameter"), "{m}");
    let m = refused(|r| r["filters"][0]["datasets"] = json!(["missing"]));
    assert!(m.contains("not a dataset"), "{m}");
    let m = refused(|r| r["pages"][0]["widgets"][0]["dataset"] = Value::Null);
    assert!(m.contains("names no dataset"), "{m}");
}

#[test]
fn sizes_positions_and_schedule_are_bounded() {
    let m = refused(|r| r["pages"][0]["widgets"][0]["position"]["x"] = json!(8));
    assert!(m.contains("12-column"), "{m}");
    let m = refused(|r| r["title"] = json!("  "));
    assert!(m.contains("title"), "{m}");
    let m = refused(|r| r["pages"] = json!([]));
    assert!(m.contains("pages"), "{m}");
    let m = refused(|r| r["pages"][0]["widgets"][1]["id"] = json!("w1"));
    assert!(m.contains("twice"), "{m}");
    refused(|r| r["refresh"]["cron"] = json!("not a cron"));
    let m = refused(|r| r["pages"][0]["widgets"][0]["type"] = json!("radar"));
    assert!(m.contains("malformed"), "{m}");
}

#[test]
fn levels_follow_the_model_and_ladder() {
    assert_eq!(
        DashboardLevel::CanRun.grant_relation().unwrap(),
        "g_can_run"
    );
    assert_eq!(DashboardLevel::CanEdit.check_relation(), "can_edit");
    assert_eq!(DashboardLevel::IsOwner.check_relation(), "owner");
    assert!(DashboardLevel::IsOwner.grant_relation().is_err());
    assert!(DashboardLevel::CanRun.sees_draft() && !DashboardLevel::CanView.sees_draft());
    assert!(DashboardLevel::CanEdit.edits() && !DashboardLevel::CanRun.edits());
    assert!(dashboard_change("bob", &["IS_OWNER".into()], &[]).is_err());
    assert!(dashboard_change("bob", &["can run".into()], &[]).is_ok());
}

#[test]
fn page_keys_round_trip() {
    let k = DashboardKey {
        title: "a:b".into(),
        id: uuid::Uuid::nil(),
    };
    assert_eq!(DashboardKey::decode(&k.encode()).unwrap(), k);
    assert!(DashboardKey::decode("nope").is_err());
}
