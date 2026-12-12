//! STS adapter: the saas CredentialVendor strategy, where the metastore mints
//! credentials itself with AssumeRole and an inline session policy
//! (P-CRED-01). In hybrid `signed_grant` replaces it (R-07).

pub mod policy;

use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::sigv4::{SignedRequest, SigningKey, sign, uri_encode};
use crate::config::{S3Config, StsConfig};
use lake_catalog::ports::{CredentialRequest, CredentialVendor, StorageKeys, VendedCredential};
use lake_kernel::application::AppResult;

pub struct StsVendor {
    http: reqwest::Client,
    sts: StsConfig,
    s3: S3Config,
}

impl StsVendor {
    pub fn new(sts: StsConfig, s3: S3Config) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(StsVendor { http, sts, s3 })
    }

    /// POST a signed AssumeRole form; returns the response XML.
    async fn post_assume_role(&self, session: &str, policy: &str) -> Result<String> {
        let url = reqwest::Url::parse(&format!("{}/", self.sts.endpoint.trim_end_matches('/')))
            .context("STS endpoint")?;
        let duration = self.sts.duration_secs.to_string();
        let form = [
            ("Action", "AssumeRole"),
            ("Version", "2011-06-15"),
            ("RoleArn", self.sts.role_arn.as_str()),
            ("RoleSessionName", session),
            ("Policy", policy),
            ("DurationSeconds", duration.as_str()),
        ]
        .iter()
        .map(|(k, v)| format!("{k}={}", uri_encode(v, false)))
        .collect::<Vec<_>>()
        .join("&");
        let content_type = "application/x-www-form-urlencoded";
        let key = SigningKey {
            access_key: &self.sts.access_key,
            secret_key: &self.sts.secret_key,
            session_token: None,
            region: &self.s3.region,
            service: "sts",
        };
        let signed = SignedRequest {
            method: "POST",
            url: &url,
            extra: &[("content-type", content_type)],
            payload: form.as_bytes(),
        };
        let headers = sign(&signed, &key, Utc::now());
        let mut req = self
            .http
            .post(url)
            .header("content-type", content_type)
            .body(form);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.send().await.context("STS unreachable")?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!(
                "AssumeRole failed ({status}): {}",
                tag(&body, "Message").unwrap_or(&body)
            );
        }
        Ok(body)
    }

    async fn assume_role(&self, session: &str, policy: &str) -> Result<StorageKeys> {
        let body = self.post_assume_role(session, policy).await?;
        let expires_at: DateTime<Utc> = tag(&body, "Expiration")
            .context("AssumeRole response has no Expiration")?
            .parse()
            .context("Expiration")?;
        let field = |name: &str| {
            tag(&body, name)
                .with_context(|| name.to_string())
                .map(String::from)
        };
        Ok(StorageKeys {
            access_key_id: field("AccessKeyId")?,
            secret_access_key: field("SecretAccessKey")?,
            session_token: field("SessionToken")?,
            expires_at,
            endpoint: self.s3.endpoint.clone(),
            region: self.s3.region.clone(),
            path_style: true,
        })
    }
}

/// Text of the first `<name>...</name>` element (the STS response is flat enough).
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(xml[start..end].trim())
}

/// RoleSessionName allows [\w+=,.@-]{2,64}.
fn session_name(principal: &str) -> String {
    let clean: String = principal
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "+=,.@-_".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    format!("lake-{clean}")
}

#[async_trait]
impl CredentialVendor for StsVendor {
    async fn vend(&self, request: &CredentialRequest) -> AppResult<VendedCredential> {
        let policy = policy::session_policy(&request.location, request.access)?;
        let keys = self
            .assume_role(&session_name(&request.principal), &policy)
            .await?;
        Ok(VendedCredential::Keys(keys))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flat_xml() {
        let xml = "<A><Credentials><AccessKeyId>AK</AccessKeyId><Expiration>2026-01-01T00:00:00Z</Expiration></Credentials></A>";
        assert_eq!(tag(xml, "AccessKeyId"), Some("AK"));
        assert_eq!(tag(xml, "Missing"), None);
    }

    #[test]
    fn session_names_are_valid() {
        assert_eq!(session_name("a b"), "lake-a-b");
        assert!(session_name(&"x".repeat(100)).len() <= 64);
    }
}
