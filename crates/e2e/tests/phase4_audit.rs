//! Phase-4 exit criteria for the audit log (contracts/architecture.yaml
//! #rollout.phase_4, business-spec audit): every API call - allowed, denied,
//! unauthenticated, invalid or to no operation at all - leaves exactly one
//! event; only marked governance operations keep their body and no event
//! keeps a token; no API call changes or deletes an event. Listing access
//! (AC-AUDIT-03) is in phase4_audit_listing.rs.
//!
//! The system-table export stays off in this binary (harness::metastore).

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::audit::ACCOUNT_EVENTS;
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::audit::{Tagged, having, only};
use lake_e2e::harness::{Stack, unique};
use serde_json::{Value, json};

const CATALOGS: &str = "/2.1/unity-catalog/catalogs";
/// What the admin grants the user on the test's catalog (getCatalog checks BROWSE).
const READ_CATALOG: &[&str] = &["BROWSE", "USE CATALOG"];

fn permissions(catalog: &str) -> String {
    format!("/2.1/unity-catalog/permissions/catalog/{catalog}")
}

fn grant_body(principal: &str, privileges: &[&str]) -> Value {
    json!({ "changes": [{ "principal": principal, "add": privileges }] })
}

/// (action, status, internal) of one call, as its event must record it.
type Expected = (&'static str, u16, bool);

/// The admin creates a catalog and grants `user` READ_CATALOG on it: two
/// marked operations whose bodies the events keep.
async fn admin_setup(stack: &Stack, t: &Tagged, user: &str) -> Result<String> {
    let catalog = unique("e2e_aud");
    let admin = stack.admin();
    let (s, v) = t
        .call(&admin, "POST", CATALOGS, Some(json!({ "name": catalog })))
        .await?;
    ensure!(s == 200, "createCatalog: {s} {v}");
    let body = grant_body(user, READ_CATALOG);
    let (s, v) = t
        .call(&admin, "PATCH", &permissions(&catalog), Some(body))
        .await?;
    ensure!(s == 200, "updatePermissions: {s} {v}");
    Ok(catalog)
}

/// A submitted SQL job (an unmarked body), cancelled at once.
async fn submit_and_cancel(
    t: &Tagged,
    api: &Api,
    catalog: &str,
    marker: &str,
) -> Result<Vec<Expected>> {
    let body = json!({
        "kind": "sql",
        "max_attempts": 1,
        "payload": { "catalog": catalog, "sql": format!("SELECT '{marker}' AS m") },
    });
    let (s, job) = t.call(api, "POST", "/1.0/lake/jobs", Some(body)).await?;
    ensure!((200..300).contains(&s), "submitJob: {s} {job}");
    let id = job["id"].as_str().context("job id")?;
    let path = format!("/1.0/lake/jobs/{id}/cancel");
    let (c, v) = t.call(api, "POST", &path, None).await?;
    ensure!(c == 200, "cancelJob: {c} {v}");
    Ok(vec![("submitJob", s, false), ("cancelJob", 200, false)])
}

/// The user's calls: allowed (external and internal), denied, invalid, a
/// job with SQL, a data token. Returns the expected events and the data token.
async fn user_calls(
    stack: &Stack,
    t: &Tagged,
    user: &str,
    catalog: &str,
    marker: &str,
) -> Result<(Vec<Expected>, String)> {
    let (api, job) = (stack.user(user), stack.job(user));
    let one = format!("{CATALOGS}/{catalog}");
    let (s, v) = t.call(&api, "GET", &one, None).await?;
    ensure!(s == 200, "getCatalog: {s} {v}");
    let (s, v) = t.call(&job, "GET", &one, None).await?;
    ensure!(s == 200, "getCatalog as a job: {s} {v}");
    let body = grant_body(user, &["MODIFY"]);
    let (s, v) = t
        .call(&api, "PATCH", &permissions(catalog), Some(body))
        .await?;
    ensure!(
        s == 403 && v["error_code"] == json!("PERMISSION_DENIED"),
        "{s} {v}"
    );
    let (s, v) = t
        .call(&api, "GET", &format!("{CATALOGS}?max_results=-1"), None)
        .await?;
    ensure!(
        s == 400 && v["error_code"] == json!("INVALID_PARAMETER_VALUE"),
        "{s} {v}"
    );
    let mut expected = vec![
        ("getCatalog", 200, false),
        ("getCatalog", 200, true),
        ("updatePermissions", 403, false),
        ("listCatalogs", 400, false),
    ];
    expected.extend(submit_and_cancel(t, &api, catalog, marker).await?);
    let body = json!({ "ttl_seconds": 60 });
    let (s, v) = t
        .call(&api, "POST", "/1.0/lake/data-tokens", Some(body))
        .await?;
    ensure!(s == 200, "createDataToken: {s} {v}");
    expected.push(("createDataToken", 200, false));
    Ok((expected, v["token"].as_str().context("token")?.to_string()))
}

fn service_of(action: &str) -> &'static str {
    match action {
        "getCatalog" | "listCatalogs" | "createCatalog" => "catalog",
        "updatePermissions" => "permissions",
        "submitJob" | "cancelJob" => "jobs",
        "createDataToken" => "serving",
        _ => "unknown",
    }
}

/// The user's events are exactly the expected ones, each with its service;
/// only the marked createDataToken kept its body.
fn check_user_events(events: &[Value], user: &str, expected: &[Expected]) -> Result<()> {
    let mut seen: Vec<(String, u64, bool)> = Vec::new();
    for e in having(events, "principal", &json!(user)) {
        let action = e["action"].as_str().unwrap_or_default();
        if action == "unknown" {
            continue;
        }
        ensure!(e["service"] == json!(service_of(action)), "{e}");
        ensure!(e["workspace_id"].is_string(), "no calling workspace: {e}");
        // updatePermissions is marked; whether a denied call keeps its body
        // is not specified, so only the unmarked operations are checked here.
        if action != "updatePermissions" && action != "createDataToken" {
            ensure!(
                e["request_params"].is_null(),
                "an unmarked body was kept: {e}"
            );
        }
        let status = e["status_code"].as_u64().unwrap_or_default();
        ensure!(
            (status >= 400) == e["error_code"].is_string(),
            "error_code: {e}"
        );
        seen.push((action.to_string(), status, e["internal"] == json!(true)));
    }
    let mut want: Vec<(String, u64, bool)> = expected
        .iter()
        .map(|(a, s, i)| (a.to_string(), u64::from(*s), *i))
        .collect();
    seen.sort();
    want.sort();
    ensure!(
        seen == want,
        "the user's events {seen:?}, expected {want:?}"
    );
    let token = only(events, "createDataToken", |e| {
        e["action"] == json!("createDataToken")
    })?;
    ensure!(
        token["request_params"] == json!({ "ttl_seconds": 60 }),
        "{token}"
    );
    Ok(())
}

/// The admin's two marked calls kept their bodies exactly as sent.
fn check_admin_events(events: &[Value], admin: &str, catalog: &str, user: &str) -> Result<()> {
    let mine = having(events, "principal", &json!(admin));
    ensure!(mine.len() == 2, "{mine:#?}");
    let create = only(events, "createCatalog", |e| {
        e["action"] == json!("createCatalog")
    })?;
    ensure!(
        create["request_params"] == json!({ "name": catalog }),
        "{create}"
    );
    ensure!(
        create["status_code"] == json!(200) && create["service"] == json!("catalog"),
        "{create}"
    );
    let grant = only(events, "the admin's grant", |e| {
        e["action"] == json!("updatePermissions") && e["status_code"] == json!(200)
    })?;
    ensure!(
        grant["request_params"] == grant_body(user, READ_CATALOG),
        "{grant}"
    );
    ensure!(grant["method"] == json!("PATCH"), "{grant}");
    let path = grant["path"].as_str().unwrap_or_default();
    ensure!(
        path.ends_with(&permissions(catalog)) && !path.contains('?'),
        "{grant}"
    );
    Ok(())
}

/// One event for the unauthenticated call (no principal, no workspace) and
/// one for the path no operation serves.
fn check_anonymous_events(events: &[Value], unknown_path: &str, user: &str) -> Result<()> {
    let unauth = only(events, "the unauthenticated call", |e| {
        e["status_code"] == json!(401)
    })?;
    ensure!(
        unauth["principal"].is_null() && unauth["workspace_id"].is_null(),
        "{unauth}"
    );
    ensure!(
        unauth["action"] == json!("listCatalogs") && unauth["service"] == json!("catalog"),
        "{unauth}"
    );
    ensure!(unauth["error_code"] == json!("UNAUTHENTICATED"), "{unauth}");
    let unknown = only(events, "the unknown path", |e| {
        e["path"]
            .as_str()
            .is_some_and(|p| p.ends_with(unknown_path))
    })?;
    ensure!(unknown["status_code"] == json!(404), "{unknown}");
    ensure!(
        unknown["action"] == json!("unknown") && unknown["service"] == json!("unknown"),
        "{unknown}"
    );
    ensure!(
        unknown["principal"].is_null() || unknown["principal"] == json!(user),
        "{unknown}"
    );
    Ok(())
}

/// No event carries a bearer token, the job's SQL or the data token.
fn check_no_secrets(events: &[Value], secrets: &[&str]) -> Result<()> {
    let text = serde_json::to_string(events)?;
    for secret in secrets {
        ensure!(!text.contains(secret), "an event carries {secret:?}");
    }
    // Signed tokens (job and data) start with base64url("{\"").
    ensure!(
        !text.contains("eyJ"),
        "an event carries a signed token: {text}"
    );
    Ok(())
}

// covers("AC-AUDIT-01")
#[tokio::test]
async fn every_call_leaves_exactly_one_event_and_no_token() {
    let stack = Stack::up().unwrap();
    let t = Tagged::new();
    let user = unique("e2e_aud_user");
    let marker = unique("e2e_sql_marker");
    let catalog = admin_setup(&stack, &t, &user).await.unwrap();
    let (expected, data_token) = user_calls(&stack, &t, &user, &catalog, &marker)
        .await
        .unwrap();
    let bogus = unique("not-a-token");
    let (s, v) = t
        .call(&Api::new(&stack.base, &bogus), "GET", CATALOGS, None)
        .await
        .unwrap();
    assert_eq!(s, 401, "{v}");
    let unknown_path = format!("/1.0/lake/{}", unique("no-such-operation"));
    let (s, v) = t
        .call(&stack.user(&user), "GET", &unknown_path, None)
        .await
        .unwrap();
    assert_eq!(s, 404, "{v}");

    let events = t.settled(&stack).await.unwrap();
    assert_eq!(events.len(), t.sent(), "one event per call: {events:#?}");
    check_user_events(&events, &user, &expected).unwrap();
    check_admin_events(&events, &stack.admin_name(), &catalog, &user).unwrap();
    check_anonymous_events(&events, &unknown_path, &user).unwrap();
    let dev_token = format!("dev:{user}");
    let job_token = format!("devjob:{user}");
    let secrets = [
        dev_token.as_str(),
        job_token.as_str(),
        bogus.as_str(),
        marker.as_str(),
        data_token.as_str(),
        "Bearer",
    ];
    check_no_secrets(&events, &secrets).unwrap();
}

// covers("AC-AUDIT-02")
#[tokio::test]
async fn no_api_call_changes_or_deletes_an_event_and_each_attempt_is_audited() {
    let stack = Stack::up().unwrap();
    let t = Tagged::new();
    let acct = stack.account_admin();
    let (s, v) = t.call(&acct, "GET", CATALOGS, None).await.unwrap();
    assert_eq!(s, 200, "{v}");
    let target = t.settled(&stack).await.unwrap().remove(0);
    let id = target["event_id"].as_str().unwrap().to_string();
    let one = format!("{ACCOUNT_EVENTS}/{id}");
    let body = json!({ "status_code": 200, "principal": "someone_else" });
    let attempts = [
        ("DELETE", one.clone(), None),
        ("PATCH", one.clone(), Some(body.clone())),
        ("PUT", one.clone(), Some(body.clone())),
        ("DELETE", ACCOUNT_EVENTS.to_string(), None),
        ("PATCH", ACCOUNT_EVENTS.to_string(), Some(body.clone())),
        ("POST", ACCOUNT_EVENTS.to_string(), Some(body)),
    ];
    for (method, path, body) in &attempts {
        let (s, v) = t.call(&acct, method, path, body.clone()).await.unwrap();
        assert!(s == 404 || s == 405, "{method} {path}: {s} {v}");
    }
    let events = t.settled(&stack).await.unwrap();
    assert_eq!(events.len(), attempts.len() + 1, "{events:#?}");
    for (method, path, _) in &attempts {
        let e = only(&events, &format!("{method} {path}"), |e| {
            e["method"] == json!(method)
                && e["path"]
                    .as_str()
                    .is_some_and(|p| p.ends_with(path.as_str()))
        })
        .unwrap();
        assert!(matches!(e["status_code"].as_u64(), Some(404 | 405)), "{e}");
    }
    let again = t.events(&stack).await.unwrap();
    let unchanged = again.iter().find(|e| e["event_id"] == json!(id));
    assert_eq!(unchanged, Some(&target), "the event changed");
}
