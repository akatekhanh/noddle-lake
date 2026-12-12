//! Phase-4 exit criterion AC-AUDIT-03 (business-spec audit): an account
//! admin lists the account's events with filters (principal, action,
//! outcome, time range, workspace) and keyset paging that returns every
//! event once, newest first; a workspace admin lists only its workspace's
//! events; a member who is not its admin and an outsider are denied, and
//! the denials are themselves events.
//!
//! The system-table export stays off in this binary (harness::metastore).

use anyhow::{Context, Result, ensure};
use lake_e2e::clients::audit::{ACCOUNT_EVENTS, workspace_events};
use lake_e2e::clients::metastore::Api;
use lake_e2e::harness::audit::{Tagged, ids, now_ms};
use lake_e2e::harness::{Stack, unique};
use serde_json::{Value, json};
use std::time::Duration;

const CATALOGS: &str = "/2.1/unity-catalog/catalogs";

/// A workspace with an admin and a member who are not account admins, and
/// calls from inside it and from the default workspace.
struct Scene {
    ws: String,
    ws_admin: String,
    member: String,
    outsider: String,
    /// Between the member's second and third listCatalogs in the workspace.
    mid: i64,
}

async fn scene(stack: &Stack, t: &Tagged) -> Result<Scene> {
    let name = unique("e2eaudws");
    let created = stack.account_admin().create_workspace(&name).await?;
    let ws = created["id"].as_str().context("workspace id")?.to_string();
    let (ws_admin, member) = (unique("e2e_aud_wsadmin"), unique("e2e_aud_member"));
    let acct = stack.account_admin();
    acct.add_workspace_roles(&ws, &ws_admin, &["MEMBER", "WORKSPACE_ADMIN"])
        .await?;
    acct.add_workspace_roles(&ws, &member, &["MEMBER"]).await?;
    let inside = Api::new(&stack.base, &format!("dev:{member}@{name}"));
    let mut mid = 0;
    for i in 0..3 {
        if i == 2 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            mid = now_ms();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let (s, v) = t.call(&inside, "GET", CATALOGS, None).await?;
        ensure!(s == 200, "{s} {v}");
    }
    let missing = format!("{CATALOGS}/{}", unique("missing"));
    let (s, _) = t.call(&inside, "GET", &missing, None).await?;
    ensure!(s >= 400, "getCatalog of a missing catalog: {s}");
    let ws_admin_inside = Api::new(&stack.base, &format!("dev:{ws_admin}@{name}"));
    t.call(&ws_admin_inside, "GET", CATALOGS, None).await?;
    t.call(&stack.user(&member), "GET", CATALOGS, None).await?;
    t.settled(stack).await?;
    let outsider = unique("e2e_aud_outsider");
    Ok(Scene {
        ws,
        ws_admin,
        member,
        outsider,
        mid,
    })
}

/// Lists `path` as `api` with `filters` (strings) over all pages.
async fn list(api: &Api, path: &str, filters: &[(&str, &str)]) -> Result<Vec<Value>> {
    let owned: Vec<(&str, String)> = filters.iter().map(|(k, v)| (*k, v.to_string())).collect();
    api.all_audit_events(path, &owned).await
}

/// How many of the member's events in the workspace match `extra` too.
async fn count(stack: &Stack, s: &Scene, extra: &[(&str, &str)]) -> Result<usize> {
    let mut filters = vec![
        ("workspace_id", s.ws.as_str()),
        ("principal", s.member.as_str()),
    ];
    filters.extend_from_slice(extra);
    let events = list(&stack.account_admin(), ACCOUNT_EVENTS, &filters).await?;
    Ok(events.len())
}

/// The account admin's filters: workspace, principal, action, outcome, time.
async fn check_filters(stack: &Stack, s: &Scene) -> Result<()> {
    let in_ws = list(
        &stack.account_admin(),
        ACCOUNT_EVENTS,
        &[("workspace_id", s.ws.as_str())],
    )
    .await?;
    ensure!(in_ws.len() == 5, "the workspace's events: {in_ws:#?}");
    ensure!(
        in_ws.iter().all(|e| e["workspace_id"] == json!(s.ws)),
        "{in_ws:#?}"
    );
    ensure!(
        count(stack, s, &[]).await? == 4,
        "member events in the workspace"
    );
    let action = ("action", "listCatalogs");
    ensure!(count(stack, s, &[action]).await? == 3, "by action");
    ensure!(
        count(stack, s, &[("outcome", "failure")]).await? == 1,
        "failures"
    );
    ensure!(
        count(stack, s, &[("outcome", "success")]).await? == 3,
        "successes"
    );
    let mid = s.mid.to_string();
    let after = count(stack, s, &[action, ("start_time", mid.as_str())]).await?;
    ensure!(after == 1, "start_time keeps the later event only: {after}");
    let before = count(stack, s, &[action, ("end_time", mid.as_str())]).await?;
    ensure!(
        before == 2,
        "end_time keeps the earlier events only: {before}"
    );
    Ok(())
}

/// Pages of two return every event once, newest first, like one big page.
async fn check_paging(stack: &Stack, s: &Scene) -> Result<()> {
    let acct = stack.account_admin();
    let whole = list(&acct, ACCOUNT_EVENTS, &[("principal", s.member.as_str())]).await?;
    ensure!(whole.len() == 5, "{whole:#?}");
    let paged = list(
        &acct,
        ACCOUNT_EVENTS,
        &[("principal", s.member.as_str()), ("max_results", "2")],
    )
    .await?;
    ensure!(
        ids(&paged) == ids(&whole),
        "paged {:?} vs whole {:?}",
        ids(&paged),
        ids(&whole)
    );
    let key = |e: &Value| {
        (
            e["event_time"].as_i64().unwrap_or_default(),
            e["event_id"].as_str().unwrap_or_default().to_string(),
        )
    };
    ensure!(
        whole.windows(2).all(|w| key(&w[0]) > key(&w[1])),
        "not newest first: {whole:#?}"
    );
    let first = acct
        .audit_page(
            ACCOUNT_EVENTS,
            &[("principal", s.member.clone()), ("max_results", "2".into())],
        )
        .await?;
    ensure!(
        first["events"].as_array().map(Vec::len) == Some(2),
        "{first}"
    );
    ensure!(first["next_page_token"].is_string(), "{first}");
    Ok(())
}

/// The workspace admin lists its workspace only; members and outsiders get 403.
async fn check_workspace_access(stack: &Stack, s: &Scene) -> Result<()> {
    let ws_admin = stack.user(&s.ws_admin);
    let mine = list(&ws_admin, &workspace_events(&s.ws), &[]).await?;
    ensure!(mine.len() == 5, "{mine:#?}");
    ensure!(
        mine.iter().all(|e| e["workspace_id"] == json!(s.ws)),
        "{mine:#?}"
    );
    let filtered = list(
        &ws_admin,
        &workspace_events(&s.ws),
        &[("principal", s.member.as_str())],
    )
    .await?;
    ensure!(filtered.len() == 4, "{filtered:#?}");
    for (who, path) in [
        (&s.ws_admin, ACCOUNT_EVENTS.to_string()),
        (&s.member, workspace_events(&s.ws)),
        (&s.member, ACCOUNT_EVENTS.to_string()),
        (&s.outsider, workspace_events(&s.ws)),
        (&s.outsider, ACCOUNT_EVENTS.to_string()),
    ] {
        let (status, body) = stack.user(who).get_with(&path, &[]).await?;
        ensure!(status == 403, "{who} {path}: {status} {body}");
        ensure!(body["error_code"] == json!("PERMISSION_DENIED"), "{body}");
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let denied = list(
        &stack.account_admin(),
        ACCOUNT_EVENTS,
        &[("principal", s.outsider.as_str())],
    )
    .await?;
    ensure!(
        denied.len() == 2,
        "the denied listings are audited: {denied:#?}"
    );
    ensure!(
        denied
            .iter()
            .all(|e| e["service"] == json!("audit") && e["status_code"] == json!(403)),
        "{denied:#?}"
    );
    Ok(())
}

// covers("AC-AUDIT-03")
#[tokio::test]
async fn account_admins_list_everything_workspace_admins_only_their_workspace() {
    let stack = Stack::up().unwrap();
    let t = Tagged::new();
    let s = scene(&stack, &t).await.unwrap();
    check_filters(&stack, &s).await.unwrap();
    check_paging(&stack, &s).await.unwrap();
    check_workspace_access(&stack, &s).await.unwrap();
}
