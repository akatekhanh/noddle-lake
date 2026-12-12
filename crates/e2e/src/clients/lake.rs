//! Phase 6-10 operations of the metastore API: computes, workflows, query
//! history, the permissions API. Every call returns (status, body) so tests
//! assert refusals as easily as successes.

use super::metastore::Api;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub const COMPUTES: &str = "/1.0/lake/computes";
pub const WORKFLOWS: &str = "/1.0/lake/workflows";

pub fn compute_path(id: &str, rest: &str) -> String {
    format!("{COMPUTES}/{id}{rest}")
}

pub fn workflow_path(id: &str, rest: &str) -> String {
    format!("{WORKFLOWS}/{id}{rest}")
}

/// Fails unless `reply` has HTTP `status`, naming `what`.
pub fn expect(what: &str, reply: (u16, Value), status: u16) -> Result<Value> {
    let (s, v) = reply;
    if s != status {
        bail!("{what}: expected HTTP {status}, got HTTP {s} {v}");
    }
    Ok(v)
}

/// Fails unless `reply` is a 2xx, naming `what`.
pub fn ok(what: &str, reply: (u16, Value)) -> Result<Value> {
    let (s, v) = reply;
    if !(200..300).contains(&s) {
        bail!("{what}: HTTP {s} {v}");
    }
    Ok(v)
}

/// issueOAuthToken (client credentials, form-encoded, no bearer) for a
/// service principal's application id and secret, scoped to `workspace`.
pub async fn oauth_token(
    base: &str,
    client_id: &str,
    secret: &str,
    workspace: &str,
) -> Result<(u16, Value)> {
    let url = format!("{}/api/1.0/lake/oauth/token", base.trim_end_matches('/'));
    let scope = format!("workspace:{workspace}");
    let form = [
        ("grant_type", "client_credentials"),
        ("client_id", client_id),
        ("client_secret", secret),
        ("scope", scope.as_str()),
    ];
    let resp = reqwest::Client::new().post(&url).form(&form).send().await?;
    let status = resp.status().as_u16();
    let text = resp.text().await?;
    Ok((
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    ))
}

impl Api {
    pub async fn get(&self, path: &str) -> Result<(u16, Value)> {
        self.call("GET", path, None, &[]).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Result<(u16, Value)> {
        self.call("POST", path, Some(body), &[]).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Result<(u16, Value)> {
        self.call("PUT", path, Some(body), &[]).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Result<(u16, Value)> {
        self.call("PATCH", path, Some(body), &[]).await
    }

    pub async fn delete(&self, path: &str) -> Result<(u16, Value)> {
        self.call("DELETE", path, None, &[]).await
    }

    /// createCompute; the body names engine, kind and the rest.
    pub async fn create_compute(&self, body: Value) -> Result<(u16, Value)> {
        self.post(COMPUTES, body).await
    }

    pub async fn compute(&self, id: &str) -> Result<Value> {
        expect("getCompute", self.get(&compute_path(id, "")).await?, 200)
    }

    /// updateComputePermissions adding `level` for `principal`.
    pub async fn grant_compute(&self, id: &str, principal: &str, level: &str) -> Result<Value> {
        let body = json!({ "changes": [{ "principal": principal, "add": [level] }] });
        let reply = self.patch(&compute_path(id, "/permissions"), body).await?;
        expect("updateComputePermissions", reply, 200)
    }

    /// Polls getCompute until `done` holds for it.
    pub async fn wait_compute(
        &self,
        id: &str,
        timeout: Duration,
        done: impl Fn(&Value) -> bool,
    ) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        loop {
            let c = self.compute(id).await?;
            if done(&c) {
                return Ok(c);
            }
            if Instant::now() > deadline {
                bail!("compute {id} did not get there in {timeout:?}: {c}");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// submitJob of a sql job on `compute` (None: the workspace default).
    pub async fn submit_sql_on(
        &self,
        catalog: &str,
        sql: &str,
        compute: Option<&str>,
    ) -> Result<(u16, Value)> {
        let mut body = json!({
            "kind": "sql",
            "max_attempts": 1,
            "payload": { "catalog": catalog, "sql": sql },
        });
        if let Some(c) = compute {
            body["compute_id"] = json!(c);
        }
        self.post("/1.0/lake/jobs", body).await
    }

    /// runWorkflow: the new run.
    pub async fn run_workflow(&self, id: &str) -> Result<Value> {
        let reply = self.post(&workflow_path(id, "/runs"), json!({})).await?;
        match reply.0 {
            200..=202 => Ok(reply.1),
            s => bail!("runWorkflow {id}: HTTP {s} {}", reply.1),
        }
    }

    pub async fn workflow_run(&self, id: &str, run: &str) -> Result<Value> {
        let path = workflow_path(id, &format!("/runs/{run}"));
        expect("getWorkflowRun", self.get(&path).await?, 200)
    }

    /// Polls getWorkflowRun until `done` holds for it.
    pub async fn wait_run(
        &self,
        id: &str,
        run: &str,
        timeout: Duration,
        done: impl Fn(&Value) -> bool,
    ) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        loop {
            let r = self.workflow_run(id, run).await?;
            if done(&r) {
                return Ok(r);
            }
            if Instant::now() > deadline {
                bail!("run {run} of {id} did not get there in {timeout:?}: {r}");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Every run of a workflow (first page; tests make few).
    pub async fn workflow_runs(&self, id: &str) -> Result<Vec<Value>> {
        let page = expect(
            "listWorkflowRuns",
            self.get(&workflow_path(id, "/runs?max_results=100"))
                .await?,
            200,
        )?;
        Ok(page["runs"].as_array().cloned().unwrap_or_default())
    }

    /// listQueryHistory entries (first page) for `query` (e.g. `principal=x`).
    pub async fn query_history(&self, query: &str) -> Result<Vec<Value>> {
        let path = format!("/1.0/lake/query-history?{query}");
        let page = expect("listQueryHistory", self.get(&path).await?, 200)?;
        Ok(page["entries"].as_array().cloned().unwrap_or_default())
    }
}

/// What became of a sql job: refused at submission, or its final record.
#[derive(Debug)]
pub struct JobOutcome {
    pub status: u16,
    pub job: Value,
}

impl JobOutcome {
    pub fn succeeded(&self) -> bool {
        self.status == 202 && self.job["status"] == json!("succeeded")
    }
}

impl Api {
    /// Submits a sql job (default compute) and waits for its end.
    pub async fn sql_outcome(&self, catalog: &str, sql: &str) -> Result<JobOutcome> {
        let (status, job) = self.submit_sql_on(catalog, sql, None).await?;
        if status != 202 {
            return Ok(JobOutcome { status, job });
        }
        let id = job["id"].as_str().unwrap_or_default().to_string();
        let job = self.wait_job_done(&id, Duration::from_secs(180)).await?;
        Ok(JobOutcome { status, job })
    }
}

/// True when a run (or task run) state is final.
pub fn finished(state: &Value) -> bool {
    matches!(
        state.as_str(),
        Some("succeeded" | "failed" | "cancelled" | "skipped")
    )
}

/// The task run `key` of a workflow run.
pub fn task<'a>(run: &'a Value, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    run["tasks"]
        .as_array()
        .and_then(|ts| ts.iter().find(|t| t["task_key"] == json!(key)))
        .unwrap_or(&NULL)
}
