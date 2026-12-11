//! Test harness: runs the real metastore binary against the dev stack
//! (dev/compose.yaml) on a free loopback port, one process per test.
//! Settings come from the environment, falling back to the repo's .env.

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use lake_metastore::adapters::s3::{S3Client, S3Credentials};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::process::{Child, Command};

pub const ADMIN: &str = "lake-test-admin";

fn dotenv() -> HashMap<String, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.env");
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

fn setting(env: &HashMap<String, String>, key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .or_else(|| env.get(key).cloned())
        .unwrap_or_else(|| default.to_string())
}

pub struct StackEnv {
    pub vars: Vec<(String, String)>,
    pub s3_endpoint: String,
    pub s3_access: String,
    pub s3_secret: String,
    pub database_url: String,
}

pub fn stack_env() -> StackEnv {
    let env = dotenv();
    let pg_password = setting(&env, "LAKE_PG_PASSWORD", "");
    let pg_port = setting(&env, "LAKE_PG_PORT", "5442");
    let database_url = setting(
        &env,
        "LAKE_DATABASE_URL",
        &format!("postgres://lake:{pg_password}@127.0.0.1:{pg_port}/metastore"),
    );
    let s3_endpoint = setting(
        &env,
        "LAKE_S3_ENDPOINT",
        &format!("http://127.0.0.1:{}", setting(&env, "RUSTFS_PORT", "9100")),
    );
    let s3_access = setting(
        &env,
        "LAKE_S3_ACCESS_KEY",
        &setting(&env, "RUSTFS_ACCESS_KEY", ""),
    );
    let s3_secret = setting(
        &env,
        "LAKE_S3_SECRET_KEY",
        &setting(&env, "RUSTFS_SECRET_KEY", ""),
    );
    let openfga = setting(
        &env,
        "LAKE_OPENFGA_URL",
        &format!(
            "http://127.0.0.1:{}",
            setting(&env, "OPENFGA_HTTP_PORT", "8090")
        ),
    );
    let vars = vec![
        ("LAKE_DATABASE_URL".into(), database_url.clone()),
        ("LAKE_OPENFGA_URL".into(), openfga),
        ("LAKE_S3_ENDPOINT".into(), s3_endpoint.clone()),
        ("LAKE_S3_REGION".into(), "us-east-1".into()),
        (
            "LAKE_S3_BUCKET".into(),
            setting(&env, "LAKE_S3_BUCKET", "lake"),
        ),
        ("LAKE_S3_ACCESS_KEY".into(), s3_access.clone()),
        ("LAKE_S3_SECRET_KEY".into(), s3_secret.clone()),
        (
            "LAKE_STS_ENDPOINT".into(),
            setting(&env, "LAKE_STS_ENDPOINT", &s3_endpoint),
        ),
        ("LAKE_DEV_AUTH".into(), "1".into()),
        ("LAKE_METASTORE_ADMINS".into(), ADMIN.into()),
        ("LAKE_LIST_SCAN_BUDGET".into(), "4".into()),
        ("RUST_LOG".into(), "warn".into()),
    ];
    StackEnv {
        vars,
        s3_endpoint,
        s3_access,
        s3_secret,
        database_url,
    }
}

pub struct Server {
    _child: Child,
    pub base: String,
    pub http: reqwest::Client,
    pub env: StackEnv,
}

/// A unique suffix so tests can rerun against the same stack.
pub fn unique() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..10].to_string()
}

impl Server {
    pub async fn start() -> Server {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let env = stack_env();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lake-metastore"));
        cmd.envs(env.vars.iter().cloned())
            .env("LAKE_LISTEN", format!("127.0.0.1:{port}"))
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        let child = cmd.spawn().expect("start lake-metastore");
        let server = Server {
            _child: child,
            base: format!("http://127.0.0.1:{port}/api"),
            http: reqwest::Client::new(),
            env,
        };
        for _ in 0..150 {
            if let Ok(r) = server
                .http
                .get(format!(
                    "{}/2.1/unity-catalog/metastore_summary",
                    server.base
                ))
                .send()
                .await
                && r.status() == StatusCode::UNAUTHORIZED
            {
                return server;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("lake-metastore did not start; is the dev stack up (dev/compose.yaml)?");
    }

    /// Send a request as `token` (`dev:<name>` or `devjob:<name>`).
    pub async fn call(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if path.contains("/iceberg/") {
            req = req.header("X-Iceberg-Access-Delegation", "vended-credentials");
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn get(&self, token: &str, path: &str) -> (StatusCode, Value) {
        self.call(token, Method::GET, path, None).await
    }

    pub async fn post(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(token, Method::POST, path, Some(body)).await
    }

    pub async fn metastore_id(&self) -> String {
        let (_, v) = self
            .get(&admin(), "/2.1/unity-catalog/metastore_summary")
            .await;
        v["metastore_id"].as_str().unwrap().to_string()
    }

    /// PATCH permissions; panics unless 200.
    pub async fn grant(
        &self,
        token: &str,
        securable: &str,
        name: &str,
        principal: &str,
        privs: &[&str],
    ) {
        let (s, v) = self
            .change(token, securable, name, principal, privs, &[])
            .await;
        assert_eq!(
            s,
            StatusCode::OK,
            "grant {privs:?} on {securable} {name}: {v}"
        );
    }

    pub async fn change(
        &self,
        token: &str,
        securable: &str,
        name: &str,
        principal: &str,
        add: &[&str],
        remove: &[&str],
    ) -> (StatusCode, Value) {
        let body = json!({ "changes": [{ "principal": principal, "add": add, "remove": remove }] });
        self.call(
            token,
            Method::PATCH,
            &format!("/2.1/unity-catalog/permissions/{securable}/{name}"),
            Some(body),
        )
        .await
    }

    /// A catalog `c_<sfx>` with schema `s`, owned by `owner` (who gets CREATE CATALOG).
    pub async fn catalog(&self, owner: &str, sfx: &str) -> String {
        let ms = self.metastore_id().await;
        self.grant(&admin(), "metastore", &ms, owner, &["CREATE CATALOG"])
            .await;
        let catalog = format!("c_{sfx}");
        let (s, v) = self
            .post(
                &job(owner),
                "/2.1/unity-catalog/catalogs",
                json!({ "name": catalog }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let (s, v) = self
            .post(
                &job(owner),
                "/2.1/unity-catalog/schemas",
                json!({ "name": "s", "catalog_name": catalog }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        catalog
    }

    /// Create an Iceberg table through the Iceberg REST surface.
    pub async fn table(&self, token: &str, catalog: &str, schema: &str, name: &str) -> Value {
        let body = json!({
            "name": name,
            "schema": { "type": "struct", "schema-id": 0, "fields": [
                { "id": 1, "name": "id", "required": true, "type": "long" },
                { "id": 2, "name": "v", "required": false, "type": "string" }
            ]},
            "properties": { "format-version": "2" }
        });
        let (s, v) = self.post(token, &tables_path(catalog, schema), body).await;
        assert_eq!(s, StatusCode::OK, "create {catalog}.{schema}.{name}: {v}");
        v
    }

    pub fn s3(&self, creds: Option<(&str, &str, &str)>) -> S3Client {
        let c = match creds {
            Some((a, s, t)) => S3Credentials {
                access_key: a.into(),
                secret_key: s.into(),
                session_token: Some(t.into()),
            },
            None => S3Credentials {
                access_key: self.env.s3_access.clone(),
                secret_key: self.env.s3_secret.clone(),
                session_token: None,
            },
        };
        S3Client::new(&self.env.s3_endpoint, "us-east-1", c).unwrap()
    }
}

pub fn admin() -> String {
    format!("devjob:{ADMIN}")
}

/// Token of a platform job worker acting for `who` (internal).
pub fn job(who: &str) -> String {
    format!("devjob:{who}")
}

/// Token of an external engine acting for `who`.
pub fn ext(who: &str) -> String {
    format!("dev:{who}")
}

pub fn tables_path(catalog: &str, schema: &str) -> String {
    format!("/2.1/unity-catalog/iceberg/v1/catalogs/{catalog}/namespaces/{schema}/tables")
}
