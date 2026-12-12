//! Listing and emptying a prefix of the plane's bucket (workspace purge,
//! ADR-039): ListObjectsV2 and one DeleteObject per key, path style and
//! SigV4-signed like every other S3 call of the agent. The answer is parsed
//! by hand - only `<Key>`, `<IsTruncated>` and `<NextContinuationToken>`
//! matter - rather than pulling in an XML crate.

use super::s3::S3Files;
use super::sigv4::uri_encode;
use super::xml_tag;
use crate::domain::grant::split_prefix;
use crate::ports::purge::{KeyPage, PrefixStore};
use crate::ports::{MetadataFiles, StorageError};

/// Keys per listing page (the S3 maximum).
const PAGE_SIZE: u32 = 1000;

/// The query of one ListObjectsV2 page, encoded as SigV4 canonicalises it.
fn list_query(key_prefix: &str, token: Option<&str>) -> String {
    let mut query = format!(
        "list-type=2&max-keys={PAGE_SIZE}&prefix={}",
        uri_encode(key_prefix, false)
    );
    if let Some(token) = token {
        query.push_str(&format!("&continuation-token={}", uri_encode(token, false)));
    }
    query
}

/// XML character data with its entities resolved (the five named ones and
/// numeric references); an unknown entity is kept as written.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').and_then(|end| {
            let c = entity(&rest[1..end])?;
            Some((c, end + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// The keys of a ListObjectsV2 answer and its continuation token (None
/// when the listing is complete).
fn parse_listing(xml: &str) -> Result<(Vec<String>, Option<String>), StorageError> {
    let mut keys = Vec::new();
    for block in xml.split("<Contents>").skip(1) {
        let block = block.split("</Contents>").next().unwrap_or_default();
        let key = xml_tag(block, "Key")
            .ok_or_else(|| StorageError("a listed object has no key".into()))?;
        keys.push(unescape(key));
    }
    let truncated = xml_tag(xml, "IsTruncated") == Some("true");
    if !truncated {
        return Ok((keys, None));
    }
    let token = xml_tag(xml, "NextContinuationToken")
        .filter(|t| !t.is_empty())
        .ok_or_else(|| StorageError("a truncated listing has no continuation token".into()))?;
    Ok((keys, Some(unescape(token))))
}

impl S3Files {
    /// The key part of `location`, when it is in this plane's bucket.
    fn own_key<'a>(&self, location: &'a str) -> Result<&'a str, StorageError> {
        match split_prefix(location) {
            Some((bucket, key)) if bucket == self.bucket() => Ok(key),
            _ => Err(StorageError(format!(
                "{location} is not in this plane's bucket"
            ))),
        }
    }
}

#[async_trait::async_trait]
impl PrefixStore for S3Files {
    async fn list_page(&self, prefix: &str, token: Option<&str>) -> Result<KeyPage, StorageError> {
        let key_prefix = self.own_key(prefix)?;
        let url = self.bucket_url(&list_query(key_prefix, token))?;
        let response = self.send_url(reqwest::Method::GET, url, vec![]).await?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| StorageError(e.to_string()))?;
        if !status.is_success() {
            let code = xml_tag(&body, "Code").unwrap_or("no code");
            return Err(StorageError(format!("LIST returned {status} ({code})")));
        }
        let (keys, next) = parse_listing(&body)?;
        let bucket = self.bucket();
        let locations = keys.iter().map(|k| format!("s3://{bucket}/{k}")).collect();
        Ok(KeyPage { locations, next })
    }

    async fn delete_all(&self, locations: &[String]) -> Result<(), StorageError> {
        for location in locations {
            self.own_key(location)?;
            self.delete(location).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_keys_and_token_are_read() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult><Name>lake</Name><Prefix>accounts/a/</Prefix>
<KeyCount>2</KeyCount><MaxKeys>1000</MaxKeys><IsTruncated>true</IsTruncated>
<Contents><Key>accounts/a/t/data/0.parquet</Key><Size>3</Size></Contents>
<Contents><Key>accounts/a/R&amp;D &lt;x&gt; &#233;&#x41;</Key><Size>1</Size></Contents>
<NextContinuationToken>1ab+/c=</NextContinuationToken></ListBucketResult>"#;
        let (keys, next) = parse_listing(xml).unwrap();
        assert_eq!(
            keys,
            vec!["accounts/a/t/data/0.parquet", "accounts/a/R&D <x> \u{e9}A"]
        );
        assert_eq!(next.as_deref(), Some("1ab+/c="));
    }

    #[test]
    fn a_complete_or_empty_listing_has_no_token() {
        let done = "<ListBucketResult><IsTruncated>false</IsTruncated>\
            <Contents><Key>k</Key></Contents></ListBucketResult>";
        assert_eq!(parse_listing(done).unwrap(), (vec!["k".into()], None));
        let empty = "<ListBucketResult><KeyCount>0</KeyCount></ListBucketResult>";
        assert_eq!(parse_listing(empty).unwrap(), (vec![], None));
        let broken = "<ListBucketResult><IsTruncated>true</IsTruncated></ListBucketResult>";
        assert!(parse_listing(broken).is_err());
        assert!(parse_listing("<Contents><Size>1</Size></Contents>").is_err());
    }

    #[test]
    fn unknown_entities_stay_as_written() {
        assert_eq!(unescape("a&b;c&"), "a&b;c&");
        assert_eq!(unescape("&#xZZ;&amp;"), "&#xZZ;&");
    }

    #[test]
    fn the_query_is_encoded_once() {
        assert_eq!(
            list_query("accounts/a b/", Some("x+/=")),
            "list-type=2&max-keys=1000&prefix=accounts%2Fa%20b%2F&continuation-token=x%2B%2F%3D"
        );
    }
}
