//! lake-dev-bootstrap: prepares the local RustFS for the metastore and prints
//! the LAKE_* lines for a local `.env`. Idempotent; safe to re-run.
//!
//! Run (dev stack up, repo root):
//!   dev/bootstrap.sh            # print the lines
//!   dev/bootstrap.sh --write    # also merge them into ./.env
//!
//! What it does, with the RustFS root keys (RUSTFS_ACCESS_KEY/SECRET_KEY):
//!   1. creates bucket `lake` (LAKE_S3_BUCKET);
//!   2. creates canned policy `lake-bucket` (s3:* on that bucket only);
//!   3. creates IAM users `lake-metastore` (the metastore's own S3 identity)
//!      and `lake-sts` (the parent identity for STS AssumeRole), both bound to
//!      `lake-bucket`. Secrets come from LAKE_S3_SECRET_KEY /
//!      LAKE_STS_SECRET_KEY when already set (env or .env), else are generated;
//!   4. proves AssumeRole with a prefix session policy works for `lake-sts`;
//!   5. prints the phase-2 lines: LAKE_TOKEN_KEY / LAKE_DATA_TOKEN_KEY (random
//!      dev keys, kept when already set), ClickHouse, agent stream, gateway.
//!      Run dev/pki.sh for the LAKE_AGENT_TLS_* lines;
//!   6. the control-plane service passwords (ADR-036 default, DB1):
//!      LAKE_PG_{MIGRATOR,APP,SCHEDULER,PLATFORM,OPENFGA}_PASSWORD, random,
//!      kept when already set. They are written, never printed (shown as
//!      `<hidden>`); dev/db-roles.sh gives the roles LOGIN with them.
//!
//! RustFS 1.0.7 also lets the root user AssumeRole; we still use a non-root
//! parent so a session policy is intersected with a bucket-scoped policy.

use anyhow::{Result, bail};
use lake_e2e::clients::s3::{Client, Response, prefix_policy};
use lake_e2e::clients::sigv4::Creds;
use lake_e2e::harness::env::{Env, repo_root};

const POLICY: &str = "lake-bucket";
const SERVICE_USER: &str = "lake-metastore";
const STS_USER: &str = "lake-sts";
const ROLE_ARN: &str = "arn:aws:iam::rustfs:role/lake-sts";

#[tokio::main]
async fn main() -> Result<()> {
    let write = std::env::args().any(|a| a == "--write");
    let env = Env::load();
    let endpoint = env.s3_endpoint();
    let region = env.region();
    let bucket = env.bucket();
    let root = Client::new(
        &endpoint,
        &region,
        Creds::new(env.get("RUSTFS_ACCESS_KEY")?, env.get("RUSTFS_SECRET_KEY")?),
    );

    let r = root.s3("PUT", &format!("/{bucket}"), &[], vec![]).await?;
    match r.status {
        200 => eprintln!("bucket {bucket}: created"),
        409 => eprintln!("bucket {bucket}: exists"),
        s => bail!("create bucket {bucket}: HTTP {s} {}", r.text()),
    }

    let policy = serde_json::json!({
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Action": ["s3:*"],
            "Resource": [format!("arn:aws:s3:::{bucket}"), format!("arn:aws:s3:::{bucket}/*")]
        }]
    });
    check(
        root.admin(
            "PUT",
            "add-canned-policy",
            &[("name", POLICY)],
            policy.to_string().into_bytes(),
        )
        .await?,
        "add policy",
    )?;

    let svc_secret = env
        .opt("LAKE_S3_SECRET_KEY")
        .filter(|_| env.opt("LAKE_S3_ACCESS_KEY").as_deref() == Some(SERVICE_USER));
    let sts_secret = env
        .opt("LAKE_STS_SECRET_KEY")
        .filter(|_| env.opt("LAKE_STS_ACCESS_KEY").as_deref() == Some(STS_USER));
    let svc_secret = ensure_user(&root, SERVICE_USER, svc_secret).await?;
    let sts_secret = ensure_user(&root, STS_USER, sts_secret).await?;

    // Prove the STS path before handing out the lines.
    let sts = root.with_creds(Creds::new(STS_USER, sts_secret.clone()));
    let tmp = sts
        .assume_role(
            ROLE_ARN,
            Some(&prefix_policy(&bucket, "bootstrap-check")),
            900,
        )
        .await?;
    eprintln!(
        "sts: AssumeRole as {STS_USER} ok, expires {}",
        tmp.expiration
    );

    let pg_port = env.or("LAKE_PG_PORT", "5442");
    let pg_password = env.get("LAKE_PG_PASSWORD")?;
    let mut lines = vec![
        (
            "LAKE_DATABASE_URL",
            format!("postgres://lake:{pg_password}@127.0.0.1:{pg_port}/metastore"),
        ),
        (
            "LAKE_OPENFGA_URL",
            format!("http://127.0.0.1:{}", env.or("OPENFGA_HTTP_PORT", "8090")),
        ),
        ("LAKE_S3_ENDPOINT", endpoint.clone()),
        ("LAKE_S3_REGION", region),
        ("LAKE_S3_BUCKET", bucket),
        ("LAKE_S3_ACCESS_KEY", SERVICE_USER.to_string()),
        ("LAKE_S3_SECRET_KEY", svc_secret),
        ("LAKE_STS_ENDPOINT", endpoint),
        ("LAKE_STS_ACCESS_KEY", STS_USER.to_string()),
        ("LAKE_STS_SECRET_KEY", sts_secret),
        ("LAKE_STS_ROLE_ARN", ROLE_ARN.to_string()),
        ("LAKE_DEV_AUTH", "1".to_string()),
        (
            "LAKE_METASTORE_ADMINS",
            env.or("LAKE_METASTORE_ADMINS", "admin"),
        ),
        (
            "LAKE_LISTEN",
            format!("127.0.0.1:{}", env.or("LAKE_METASTORE_PORT", "8480")),
        ),
    ];
    lines.extend(phase_two_lines(&env));
    let shown = lines.len();
    lines.extend(service_passwords(&env));
    for (i, (k, v)) in lines.iter().enumerate() {
        if i < shown {
            println!("{k}={v}");
        } else {
            println!("{k}=<hidden; dev/bootstrap.sh --write>");
        }
    }
    if write {
        merge_env_file(&lines)?;
    }
    Ok(())
}

/// Phase 2: token keys (kept when already set), the data plane's ClickHouse
/// admin and serving secrets, the agent stream and the query gateway.
/// The TLS file lines come from dev/pki.sh.
fn phase_two_lines(env: &Env) -> Vec<(&'static str, String)> {
    let random = || {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    };
    let gateway_port = env.or("LAKE_GATEWAY_PORT", "8485");
    vec![
        (
            "LAKE_TOKEN_KEY",
            env.opt("LAKE_TOKEN_KEY").unwrap_or_else(random),
        ),
        (
            "LAKE_DATA_TOKEN_KEY",
            env.opt("LAKE_DATA_TOKEN_KEY").unwrap_or_else(random),
        ),
        ("LAKE_CLICKHOUSE_URL", env.clickhouse_url()),
        ("LAKE_CLICKHOUSE_USER", env.clickhouse_user()),
        (
            "LAKE_CLICKHOUSE_PASSWORD",
            env.clickhouse_password().unwrap_or_default(),
        ),
        (
            "LAKE_SERVING_SECRET_DIR",
            repo_root()
                .join(".local/serving-secrets")
                .display()
                .to_string(),
        ),
        (
            "LAKE_METASTORE_URL",
            format!("http://127.0.0.1:{}", env.or("LAKE_METASTORE_PORT", "8480")),
        ),
        (
            "LAKE_CONTROL_URL",
            format!("https://localhost:{}", env.or("LAKE_AGENT_PORT", "8490")),
        ),
        ("LAKE_GATEWAY_LISTEN", format!("127.0.0.1:{gateway_port}")),
        (
            "LAKE_GATEWAY_URL",
            format!("http://127.0.0.1:{gateway_port}"),
        ),
    ]
}

/// The control-plane service logins' passwords (kept when already set).
fn service_passwords(env: &Env) -> Vec<(&'static str, String)> {
    [
        "LAKE_PG_MIGRATOR_PASSWORD",
        "LAKE_PG_APP_PASSWORD",
        "LAKE_PG_SCHEDULER_PASSWORD",
        "LAKE_PG_PLATFORM_PASSWORD",
        "LAKE_PG_PURGER_PASSWORD",
        "LAKE_PG_OPENFGA_PASSWORD",
    ]
    .into_iter()
    .map(|k| {
        let v = env
            .opt(k)
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        (k, v)
    })
    .collect()
}

fn check(r: Response, what: &str) -> Result<()> {
    if !r.ok() {
        bail!("{what}: HTTP {} {}", r.status, r.text());
    }
    Ok(())
}

/// Creates (or re-keys) an IAM user bound to the bucket policy; returns its secret.
async fn ensure_user(root: &Client, user: &str, secret: Option<String>) -> Result<String> {
    let secret = secret.unwrap_or_else(|| {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    });
    let body = serde_json::json!({ "secretKey": secret, "status": "enabled" }).to_string();
    check(
        root.admin("PUT", "add-user", &[("accessKey", user)], body.into_bytes())
            .await?,
        "add user",
    )?;
    let q = [
        ("policyName", POLICY),
        ("userOrGroup", user),
        ("isGroup", "false"),
    ];
    check(
        root.admin("PUT", "set-user-or-group-policy", &q, vec![])
            .await?,
        "attach policy",
    )?;
    eprintln!("user {user}: ready, policy {POLICY}");
    Ok(secret)
}

/// Replaces the given keys in ./.env (appending missing ones), keeping the rest.
fn merge_env_file(lines: &[(&str, String)]) -> Result<()> {
    let path = repo_root().join(".env");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut out: Vec<String> = old
        .lines()
        .filter(|l| !lines.iter().any(|(k, _)| l.starts_with(&format!("{k}="))))
        .map(str::to_string)
        .collect();
    if !out.iter().any(|l| l.starts_with("# lake-dev-bootstrap")) {
        out.push("# lake-dev-bootstrap (local only)".to_string());
    }
    out.extend(lines.iter().map(|(k, v)| format!("{k}={v}")));
    std::fs::write(&path, out.join("\n") + "\n")?;
    eprintln!("wrote {}", path.display());
    Ok(())
}
