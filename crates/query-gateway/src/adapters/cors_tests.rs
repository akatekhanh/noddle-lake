use super::*;
use axum::Router;
use axum::routing::post;

const APP: &str = "https://app.example.test";

fn policy() -> CorsPolicy {
    CorsPolicy::parse(" https://App.Example.test/ , http://localhost:5173,").unwrap()
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(
            header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
            HeaderValue::from_str(v).unwrap(),
        );
    }
    h
}

#[test]
fn parses_a_trimmed_lowercased_allowlist() {
    let p = policy();
    assert!(p.allows(APP));
    assert!(p.allows("http://localhost:5173"));
    assert!(!p.allows("http://localhost:5174"));
    assert!(!p.allows("https://app.example.test.evil.test"));
    assert!(!CorsPolicy::parse("").unwrap().is_enabled());
    assert!(!CorsPolicy::parse(" , ").unwrap().is_enabled());
}

#[test]
fn refuses_wildcards_paths_and_non_origins() {
    for bad in [
        "*",
        "https://*",
        "https://*.",
        "https://*..example.test",
        "https://a.*.example.test",
        "https://*example.test",
        "https://*.*.example.test",
        "https://*.example.test/path",
        "null",
        "app.example.test",
        "https://app.example.test/path",
        "ftp://app.example.test",
        "https://",
    ] {
        assert!(CorsPolicy::parse(bad).is_err(), "{bad} accepted");
    }
}

#[test]
fn a_workspace_host_pattern_allows_one_label_on_that_domain_and_port() {
    let p = CorsPolicy::parse("http://*.localhost:3470, https://app.example.test").unwrap();
    assert!(p.is_enabled());
    assert!(p.allows("http://analytics-x7k2qp.localhost:3470"));
    assert!(
        p.allows("http://Analytics-X7K2QP.localhost:3470"),
        "case-insensitive"
    );
    assert!(p.allows(APP), "exact entries still work");
    for denied in [
        "http://localhost:3470",
        "http://.localhost:3470",
        "http://a.b.localhost:3470",
        "http://-a.localhost:3470",
        "http://a-.localhost:3470",
        "http://a_b.localhost:3470",
        "http://ws.localhost:3471",
        "http://ws.localhost",
        "https://ws.localhost:3470",
        "http://ws.localhost:3470.evil.test",
        "http://ws.evil-localhost:3470",
    ] {
        assert!(!p.allows(denied), "{denied} allowed");
    }
    let h = headers(&[
        ("origin", "http://sales-eu.localhost:3470"),
        ("access-control-request-method", "POST"),
        ("access-control-request-headers", "authorization"),
    ]);
    assert_eq!(
        p.decide(&Method::OPTIONS, &h),
        Decision::PreflightAllowed("http://sales-eu.localhost:3470".into()),
        "the answer names the caller's origin, never the pattern"
    );
    let only_pattern = CorsPolicy::parse("https://*.lake.example.test").unwrap();
    assert!(only_pattern.is_enabled());
    assert!(only_pattern.allows("https://ws.lake.example.test"));
    assert!(!only_pattern.allows("https://ws.lake.example.test:8443"));
}

#[test]
fn an_empty_allowlist_passes_everything_through() {
    let p = CorsPolicy::default();
    let h = headers(&[("origin", APP), ("access-control-request-method", "POST")]);
    assert_eq!(p.decide(&Method::OPTIONS, &h), Decision::PassThrough);
    assert_eq!(p.decide(&Method::POST, &h), Decision::PassThrough);
}

#[test]
fn same_origin_requests_pass_through() {
    assert_eq!(
        policy().decide(&Method::POST, &HeaderMap::new()),
        Decision::PassThrough
    );
}

#[test]
fn decides_preflights_by_origin_method_and_headers() {
    let p = policy();
    let ask = |origin: &str, method: &str, hdrs: &str| {
        let h = headers(&[
            ("origin", origin),
            ("access-control-request-method", method),
            ("access-control-request-headers", hdrs),
        ]);
        p.decide(&Method::OPTIONS, &h)
    };
    assert_eq!(
        ask(APP, "POST", "Authorization, content-type"),
        Decision::PreflightAllowed(APP.into())
    );
    assert_eq!(ask(APP, "POST", ""), Decision::PreflightAllowed(APP.into()));
    assert_eq!(
        ask(APP, "GET", "authorization"),
        Decision::PreflightAllowed(APP.into())
    );
    assert_eq!(
        ask(APP, "DELETE", "authorization"),
        Decision::PreflightAllowed(APP.into()),
        "deleteSecret"
    );
    assert_eq!(
        ask(APP, "PATCH", "authorization"),
        Decision::PreflightDenied
    );
    assert_eq!(ask(APP, "POST", "x-api-key"), Decision::PreflightDenied);
    assert_eq!(
        ask("https://evil.test", "POST", "authorization"),
        Decision::PreflightDenied
    );
}

#[test]
fn simple_requests_carry_the_origin_only_when_allowed() {
    let p = policy();
    let allowed = headers(&[("origin", APP)]);
    let denied = headers(&[("origin", "https://evil.test")]);
    assert_eq!(
        p.decide(&Method::POST, &allowed),
        Decision::Simple(Some(APP.into()))
    );
    assert_eq!(p.decide(&Method::POST, &denied), Decision::Simple(None));
}

/// A router like the gateway's, with the middleware, on a random port.
async fn serve(policy: CorsPolicy) -> String {
    let app = Router::new()
        .route("/api/1.0/lake/query", post(|| async { "ok" }))
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(policy),
            apply,
        ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{addr}/api/1.0/lake/query")
}

fn get<'a>(r: &'a reqwest::Response, name: &str) -> Option<&'a str> {
    r.headers().get(name).and_then(|v| v.to_str().ok())
}

#[tokio::test]
async fn answers_an_allowed_preflight_without_credentials_mode() {
    let url = serve(policy()).await;
    let r = reqwest::Client::new()
        .request(Method::OPTIONS, &url)
        .header("origin", APP)
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "authorization,content-type",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 204);
    assert_eq!(get(&r, "access-control-allow-origin"), Some(APP));
    assert_eq!(
        get(&r, "access-control-allow-methods"),
        Some("POST, GET, PUT, DELETE")
    );
    assert_eq!(
        get(&r, "access-control-allow-headers"),
        Some("Authorization, Content-Type")
    );
    assert_eq!(get(&r, "access-control-max-age"), Some(MAX_AGE_SECS));
    assert_eq!(get(&r, "access-control-allow-credentials"), None);
}

#[tokio::test]
async fn refuses_a_preflight_from_another_origin() {
    let url = serve(policy()).await;
    let r = reqwest::Client::new()
        .request(Method::OPTIONS, &url)
        .header("origin", "https://evil.test")
        .header("access-control-request-method", "POST")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(get(&r, "access-control-allow-origin"), None);
}

#[tokio::test]
async fn decorates_cross_origin_posts_for_allowed_origins_only() {
    let url = serve(policy()).await;
    let http = reqwest::Client::new();
    let ok = http.post(&url).header("origin", APP).send().await.unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(get(&ok, "access-control-allow-origin"), Some(APP));
    assert_eq!(get(&ok, "vary"), Some("Origin"));
    assert_eq!(get(&ok, "access-control-allow-credentials"), None);
    let other = http
        .post(&url)
        .header("origin", "https://evil.test")
        .send()
        .await
        .unwrap();
    assert_eq!(get(&other, "access-control-allow-origin"), None);
}

#[tokio::test]
async fn sends_no_cors_headers_when_the_allowlist_is_empty() {
    let url = serve(CorsPolicy::default()).await;
    let http = reqwest::Client::new();
    let post = http.post(&url).header("origin", APP).send().await.unwrap();
    assert_eq!(post.status(), 200);
    assert_eq!(get(&post, "access-control-allow-origin"), None);
    assert_eq!(get(&post, "vary"), None);
    let preflight = http
        .request(Method::OPTIONS, &url)
        .header("origin", APP)
        .header("access-control-request-method", "POST")
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status(), 405);
    assert_eq!(get(&preflight, "access-control-allow-origin"), None);
}
