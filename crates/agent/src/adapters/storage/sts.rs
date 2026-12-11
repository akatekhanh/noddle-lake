//! STS AssumeRole with an inline session policy: the CredentialMinter of a
//! hybrid agent (R-07). The parent identity never leaves the data plane.

use super::policy::session_policy;
use super::sigv4::{SignedRequest, SigningKey, sign, uri_encode};
use super::{http_client, xml_tag};
use crate::config::StorageIdentity;
use crate::domain::grant::VerifiedGrant;
use crate::ports::{CredentialMinter, MintedCredential, StorageError};
use chrono::{DateTime, Utc};

pub struct StsMinter {
    http: reqwest::Client,
    identity: StorageIdentity,
}

fn fail(e: impl std::fmt::Display) -> StorageError {
    StorageError(e.to_string())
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

impl StsMinter {
    pub fn new(identity: StorageIdentity) -> Self {
        Self {
            http: http_client(),
            identity,
        }
    }

    /// POSTs a signed AssumeRole form; returns the response XML.
    async fn assume_role(&self, form: String) -> Result<String, StorageError> {
        let url = reqwest::Url::parse(&format!(
            "{}/",
            self.identity.sts_endpoint.trim_end_matches('/')
        ))
        .map_err(fail)?;
        let content_type = "application/x-www-form-urlencoded";
        let key = SigningKey {
            access_key: &self.identity.sts_access_key,
            secret_key: &self.identity.sts_secret_key,
            session_token: None,
            region: &self.identity.region,
            service: "sts",
        };
        let signed = SignedRequest {
            method: "POST",
            url: &url,
            extra: &[("content-type", content_type)],
            payload: form.as_bytes(),
        };
        let mut request = self
            .http
            .post(url.clone())
            .header("content-type", content_type);
        for (name, value) in sign(&signed, &key, Utc::now()) {
            request = request.header(name, value);
        }
        let response = request.body(form).send().await.map_err(fail)?;
        let status = response.status();
        let body = response.text().await.map_err(fail)?;
        if !status.is_success() {
            let message = xml_tag(&body, "Message").unwrap_or("no message");
            return Err(StorageError(format!(
                "AssumeRole failed ({status}): {message}"
            )));
        }
        Ok(body)
    }

    fn form(&self, grant: &VerifiedGrant, policy: &str, seconds: u32) -> String {
        let duration = seconds.to_string();
        let session = session_name(&grant.principal);
        let fields = [
            ("Action", "AssumeRole"),
            ("Version", "2011-06-15"),
            ("RoleArn", self.identity.role_arn.as_str()),
            ("RoleSessionName", session.as_str()),
            ("Policy", policy),
            ("DurationSeconds", duration.as_str()),
        ];
        let mut parts = Vec::with_capacity(fields.len());
        for (name, value) in fields {
            parts.push(format!("{name}={}", uri_encode(value, false)));
        }
        parts.join("&")
    }

    fn parse(&self, body: &str) -> Result<MintedCredential, StorageError> {
        let field = |name: &str| {
            xml_tag(body, name)
                .map(String::from)
                .ok_or_else(|| StorageError(format!("AssumeRole response has no {name}")))
        };
        let expires_at: DateTime<Utc> = field("Expiration")?.parse().map_err(fail)?;
        Ok(MintedCredential {
            access_key_id: field("AccessKeyId")?,
            secret_access_key: field("SecretAccessKey")?,
            session_token: field("SessionToken")?,
            expires_at_unix_ms: expires_at.timestamp_millis(),
            endpoint: self.identity.endpoint.clone(),
            region: self.identity.region.clone(),
        })
    }
}

#[async_trait::async_trait]
impl CredentialMinter for StsMinter {
    async fn mint(&self, grant: &VerifiedGrant) -> Result<MintedCredential, StorageError> {
        let (bucket, prefix) = grant
            .bucket_and_prefix()
            .ok_or_else(|| StorageError("the grant names no s3 prefix".into()))?;
        let policy = session_policy(&bucket, &prefix, grant.write).map_err(StorageError)?;
        let seconds = grant.session_secs(Utc::now().timestamp());
        let body = self.assume_role(self.form(grant, &policy, seconds)).await?;
        self.parse(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_names_are_valid() {
        assert_eq!(session_name("a b"), "lake-a-b");
        assert!(session_name(&"x".repeat(100)).len() <= 64);
    }
}
