//! Tiny S3 / STS / RustFS-admin client over reqwest + SigV4, for tests and the
//! dev bootstrap. Path-style addressing only (RustFS default).

use super::sigv4::{self, Creds, Request};
use anyhow::{Context, Result, bail};

#[derive(Clone)]
pub struct Client {
    pub endpoint: String,
    pub region: String,
    pub creds: Creds,
    http: reqwest::Client,
}

/// Plain HTTP outcome; callers decide what a status means.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Temporary credentials from AssumeRole.
#[derive(Clone, Debug)]
pub struct TempCreds {
    pub creds: Creds,
    pub expiration: chrono::DateTime<chrono::Utc>,
}

/// One signed request: what `Client::send` puts on the wire.
pub struct Call<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a [(String, String)],
    pub extra_headers: &'a [(String, String)],
    pub body: Vec<u8>,
}

impl Client {
    pub fn new(endpoint: &str, region: &str, creds: Creds) -> Self {
        Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region: region.to_string(),
            creds,
            http: reqwest::Client::new(),
        }
    }

    pub fn with_creds(&self, creds: Creds) -> Self {
        Self {
            creds,
            ..self.clone()
        }
    }

    fn host(&self) -> &str {
        self.endpoint.split("://").nth(1).unwrap_or(&self.endpoint)
    }

    pub async fn send(&self, service: &str, call: Call<'_>) -> Result<Response> {
        let Call {
            method,
            path,
            query,
            extra_headers,
            body,
        } = call;
        let req = Request {
            method,
            host: self.host(),
            path,
            query,
            extra_headers,
            body: &body,
        };
        let headers = sigv4::sign(&req, &self.creds, &self.region, service, chrono::Utc::now());
        let qs = sigv4::canonical_query(query);
        let mut url = format!("{}{}", self.endpoint, sigv4::uri_encode(path, true));
        if !qs.is_empty() {
            url = format!("{url}?{qs}");
        }
        let mut rb = self.http.request(method.parse()?, &url);
        for (k, v) in headers {
            rb = rb.header(k, v);
        }
        let resp = rb
            .body(body)
            .send()
            .await
            .with_context(|| format!("{method} {url}"))?;
        let status = resp.status().as_u16();
        Ok(Response {
            status,
            body: resp.bytes().await?.to_vec(),
        })
    }

    pub async fn s3(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Vec<u8>,
    ) -> Result<Response> {
        let call = Call {
            method,
            path,
            query,
            extra_headers: &[],
            body,
        };
        self.send("s3", call).await
    }

    pub async fn put_object(&self, bucket: &str, key: &str, body: &[u8]) -> Result<Response> {
        self.s3("PUT", &format!("/{bucket}/{key}"), &[], body.to_vec())
            .await
    }

    pub async fn get_object(&self, bucket: &str, key: &str) -> Result<Response> {
        self.s3("GET", &format!("/{bucket}/{key}"), &[], vec![])
            .await
    }

    pub async fn delete_object(&self, bucket: &str, key: &str) -> Result<Response> {
        self.s3("DELETE", &format!("/{bucket}/{key}"), &[], vec![])
            .await
    }

    pub async fn list_objects(&self, bucket: &str, prefix: &str) -> Result<Response> {
        let q = vec![
            ("list-type".into(), "2".into()),
            ("prefix".into(), prefix.into()),
        ];
        self.s3("GET", &format!("/{bucket}"), &q, vec![]).await
    }

    /// Keys from a ListObjectsV2 response body.
    pub fn keys(resp: &Response) -> Vec<String> {
        xml_all(&resp.text(), "Key")
    }

    /// STS AssumeRole with an optional inline session policy.
    pub async fn assume_role(
        &self,
        role_arn: &str,
        policy: Option<&str>,
        duration_secs: u32,
    ) -> Result<TempCreds> {
        let mut form = vec![
            ("Action".to_string(), "AssumeRole".to_string()),
            ("Version".to_string(), "2011-06-15".to_string()),
            ("RoleArn".to_string(), role_arn.to_string()),
            ("RoleSessionName".to_string(), "lake-e2e".to_string()),
            ("DurationSeconds".to_string(), duration_secs.to_string()),
        ];
        if let Some(p) = policy {
            form.push(("Policy".to_string(), p.to_string()));
        }
        let body = sigv4::canonical_query(&form).into_bytes();
        let ct = [(
            "content-type".to_string(),
            "application/x-www-form-urlencoded".to_string(),
        )];
        let call = Call {
            method: "POST",
            path: "/",
            query: &[],
            extra_headers: &ct,
            body,
        };
        let resp = self.send("sts", call).await?;
        if !resp.ok() {
            bail!("AssumeRole failed: HTTP {} {}", resp.status, resp.text());
        }
        let xml = resp.text();
        let field = |name: &str| {
            xml_first(&xml, name).with_context(|| format!("AssumeRole response lacks {name}"))
        };
        let expiration = chrono::DateTime::parse_from_rfc3339(&field("Expiration")?)?.to_utc();
        Ok(TempCreds {
            creds: Creds {
                access_key: field("AccessKeyId")?,
                secret_key: field("SecretAccessKey")?,
                session_token: Some(field("SessionToken")?),
            },
            expiration,
        })
    }

    /// RustFS admin API (`/rustfs/admin/v3/...`), plain JSON bodies.
    pub async fn admin(
        &self,
        method: &str,
        op: &str,
        query: &[(&str, &str)],
        body: Vec<u8>,
    ) -> Result<Response> {
        let q: Vec<(String, String)> = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let path = format!("/rustfs/admin/v3/{op}");
        let call = Call {
            method,
            path: &path,
            query: &q,
            extra_headers: &[],
            body,
        };
        self.send("s3", call).await
    }
}

/// First `<tag>…</tag>` text in an XML document (no entity decoding needed for
/// the fields we read).
pub fn xml_first(xml: &str, tag: &str) -> Option<String> {
    xml_all(xml, tag).into_iter().next()
}

pub fn xml_all(xml: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(after[..j].to_string());
        rest = &after[j + close.len()..];
    }
    out
}

/// A session policy allowing object read/write/list under one prefix of one bucket.
pub fn prefix_policy(bucket: &str, prefix: &str) -> String {
    let prefix = prefix.trim_end_matches('/');
    serde_json::json!({
        "Version": "2012-10-17",
        "Statement": [
            {
                "Effect": "Allow",
                "Action": ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"],
                "Resource": [format!("arn:aws:s3:::{bucket}/{prefix}/*")]
            },
            {
                "Effect": "Allow",
                "Action": ["s3:ListBucket"],
                "Resource": [format!("arn:aws:s3:::{bucket}")],
                "Condition": { "StringLike": { "s3:prefix": [format!("{prefix}/*")] } }
            }
        ]
    })
    .to_string()
}
