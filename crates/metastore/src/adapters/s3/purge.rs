//! StoragePurge over the service identity (saas managed storage, ADR-039):
//! list the keys under a prefix (ListObjectsV2) and delete them one by one.
//! The domain decides which prefixes are managed (purge::managed_prefixes);
//! this refuses anything outside `s3://<bucket>/<at least two segments>/`.

use anyhow::{Context, bail};
use async_trait::async_trait;
use chrono::Utc;

use super::S3Client;
use crate::adapters::sigv4::{SignedRequest, SigningKey, sign, uri_encode};
use crate::ports::purge::StoragePurge;
use lake_kernel::application::{AppError, AppResult};

/// Deletes managed prefixes with the metastore's own S3 identity.
pub struct S3Purge {
    client: S3Client,
    bucket: String,
}

impl S3Purge {
    pub fn new(client: S3Client, bucket: &str) -> Self {
        S3Purge {
            client,
            bucket: bucket.to_string(),
        }
    }
}

/// Text between the first `<tag>` and `</tag>` of each occurrence.
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        out.push(&after[..end]);
        rest = &after[end + close.len()..];
    }
    out
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// One ListObjectsV2 page: keys and the continuation token, if truncated.
fn parse_page(xml: &str) -> (Vec<String>, Option<String>) {
    let keys = elements(xml, "Key").into_iter().map(unescape).collect();
    let truncated = elements(xml, "IsTruncated").first() == Some(&"true");
    let next = elements(xml, "NextContinuationToken")
        .first()
        .map(|t| unescape(t))
        .filter(|_| truncated);
    (keys, next)
}

impl S3Client {
    async fn signed(
        &self,
        method: reqwest::Method,
        url: reqwest::Url,
    ) -> anyhow::Result<reqwest::Response> {
        let signing = SigningKey {
            access_key: &self.creds.access_key,
            secret_key: &self.creds.secret_key,
            session_token: self.creds.session_token.as_deref(),
            region: &self.region,
            service: "s3",
        };
        let signed = SignedRequest {
            method: method.as_str(),
            url: &url,
            extra: &[],
            payload: &[],
        };
        let mut req = self.http.request(method.clone(), url.clone());
        for (k, v) in sign(&signed, &signing, Utc::now()) {
            req = req.header(k, v);
        }
        Ok(req.send().await?)
    }

    /// The first page of keys under `prefix`.
    async fn list_page(
        &self,
        bucket: &str,
        prefix: &str,
    ) -> anyhow::Result<(Vec<String>, Option<String>)> {
        let query = format!("list-type=2&prefix={}", uri_encode(prefix, false));
        let url = reqwest::Url::parse(&format!("{}/{bucket}?{query}", self.endpoint))
            .context("S3 endpoint")?;
        let resp = self.signed(reqwest::Method::GET, url).await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            bail!("listing a prefix failed ({status})");
        }
        Ok(parse_page(&body))
    }

    async fn delete_object(&self, bucket: &str, key: &str) -> anyhow::Result<()> {
        let path = format!("/{bucket}/{}", uri_encode(key, true));
        let url =
            reqwest::Url::parse(&format!("{}{path}", self.endpoint)).context("S3 endpoint")?;
        let status = self.signed(reqwest::Method::DELETE, url).await?.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        bail!("deleting an object failed ({status})")
    }
}

/// The key prefix of `location` in `bucket`, refused unless it is at least
/// two segments deep and ends with a slash.
fn key_prefix<'a>(location: &'a str, bucket: &str) -> AppResult<&'a str> {
    let root = format!("s3://{bucket}/");
    let key = location.strip_prefix(&root).unwrap_or_default();
    let segments: Vec<&str> = key.trim_end_matches('/').split('/').collect();
    let deep = segments.len() >= 2 && segments.iter().all(|s| !s.is_empty() && *s != "..");
    if !deep || !key.ends_with('/') {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {location} is not a managed prefix of bucket {bucket}"
        )));
    }
    Ok(key)
}

#[async_trait]
impl StoragePurge for S3Purge {
    async fn delete_prefix(&self, prefix: &str) -> AppResult<u64> {
        let key = key_prefix(prefix, &self.bucket)?;
        let mut removed = 0;
        let mut last_first: Option<String> = None;
        // Deleting shifts the listing, so always read the first page again
        // until it is empty; a page that starts where the last one did means
        // the deletes did not take.
        loop {
            let (keys, _) = self
                .client
                .list_page(&self.bucket, key)
                .await
                .map_err(AppError::Unavailable)?;
            let mine: Vec<&String> = keys.iter().filter(|k| k.starts_with(key)).collect();
            if mine.is_empty() {
                return Ok(removed);
            }
            if last_first.as_deref() == Some(mine[0].as_str()) {
                return Err(AppError::internal(format!(
                    "objects under {prefix} are listed again after their deletion"
                )));
            }
            last_first = Some(mine[0].clone());
            for k in mine {
                self.client
                    .delete_object(&self.bucket, k)
                    .await
                    .map_err(AppError::Unavailable)?;
                removed += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_page_is_parsed() {
        let xml = "<ListBucketResult><IsTruncated>true</IsTruncated>\
            <Contents><Key>a/b&amp;c</Key></Contents><Contents><Key>a/d</Key></Contents>\
            <NextContinuationToken>t1</NextContinuationToken></ListBucketResult>";
        assert_eq!(
            parse_page(xml),
            (
                vec!["a/b&c".to_string(), "a/d".to_string()],
                Some("t1".into())
            )
        );
        let last = "<ListBucketResult><IsTruncated>false</IsTruncated></ListBucketResult>";
        assert_eq!(parse_page(last), (Vec::new(), None));
    }

    #[test]
    fn only_deep_prefixes_of_the_bucket_are_accepted() {
        assert_eq!(
            key_prefix("s3://lake/accounts/a/", "lake").unwrap(),
            "accounts/a/"
        );
        for bad in [
            "s3://lake/",
            "s3://lake/accounts/",
            "s3://lake/accounts/a",
            "s3://other/accounts/a/",
            "s3://lake/accounts/../x/",
            "s3://lake/accounts//x/",
        ] {
            assert!(key_prefix(bad, "lake").is_err(), "{bad}");
        }
    }
}
