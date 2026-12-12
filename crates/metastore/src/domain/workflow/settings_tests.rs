//! Tests of settings.rs (validation and defaults).

use super::*;

fn sql_task(key: &str, deps: &[&str]) -> RawTask {
    RawTask {
        key: key.into(),
        kind: "sql".into(),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        sql: Some("SELECT 1".into()),
        catalog: Some("main".into()),
        ..Default::default()
    }
}

fn raw(tasks: Vec<RawTask>) -> RawSettings {
    RawSettings {
        name: "nightly".into(),
        tasks,
        ..Default::default()
    }
}

#[test]
fn defaults_follow_the_contract() {
    let s = raw(vec![sql_task("a", &[])]).parse().unwrap();
    let t = &s.tasks[0];
    assert_eq!(
        (
            t.run_if,
            t.max_retries,
            t.retry_delay_seconds,
            t.timeout_seconds
        ),
        (RunIf::AllSucceeded, 0, 60, 0)
    );
    assert_eq!(
        (
            s.trigger.kind,
            s.trigger.timezone.as_str(),
            s.max_concurrent_runs
        ),
        (TriggerKind::Manual, "UTC", 1)
    );
}

#[test]
fn task_fields_are_checked() {
    let mut t = sql_task("A", &[]);
    assert!(raw(vec![t.clone()]).parse().is_err(), "upper-case key");
    t.key = "a".into();
    t.sql = None;
    assert!(
        raw(vec![t.clone()]).parse().is_err(),
        "sql task without sql"
    );
    let mart = RawTask {
        key: "m".into(),
        kind: "mart_refresh".into(),
        ..Default::default()
    };
    assert!(raw(vec![mart.clone()]).parse().is_err(), "no target");
    let mart = RawTask {
        target_id: Some(Uuid::nil().to_string()),
        ..mart
    };
    assert!(raw(vec![mart]).parse().is_ok());
    assert!(
        raw(vec![sql_task("a", &[]), sql_task("a", &[])])
            .parse()
            .is_err(),
        "duplicate key"
    );
}

#[test]
fn scheduled_parameters_need_defaults() {
    let mut r = raw(vec![sql_task("a", &[])]);
    r.parameters = vec![RawParameter {
        name: "day".into(),
        ty: "date".into(),
        default: None,
    }];
    assert!(r.clone().parse().is_ok(), "a manual run passes values");
    r.trigger = Some(RawTrigger {
        kind: "cron".into(),
        cron: Some("0 3 * * *".into()),
        ..Default::default()
    });
    assert!(r.clone().parse().is_err());
    r.parameters[0].default = Some("2026-13-01".into());
    assert!(r.clone().parse().is_err(), "a default of the wrong type");
    r.parameters[0].default = Some("2026-12-01".into());
    assert!(r.parse().is_ok());
}

#[test]
fn triggers_are_checked() {
    let mut r = raw(vec![sql_task("a", &[])]);
    r.trigger = Some(RawTrigger {
        kind: "cron".into(),
        cron: Some("not a cron".into()),
        ..Default::default()
    });
    assert!(r.clone().parse().is_err());
    r.trigger = Some(RawTrigger {
        kind: "table_update".into(),
        tables: vec!["c.s".into()],
        ..Default::default()
    });
    assert!(r.clone().parse().is_err());
    r.trigger = Some(RawTrigger {
        kind: "table_update".into(),
        tables: vec!["c.s.t".into()],
        ..Default::default()
    });
    assert!(r.parse().is_ok());
}

#[test]
fn page_keys_round_trip() {
    let k = WorkflowKey {
        name: "a:b".into(),
        id: Uuid::nil(),
    };
    assert_eq!(WorkflowKey::decode(&k.encode()).unwrap(), k);
}
