//! AWS Signature Version 4 for the agent's STS and S3 calls (hybrid). A copy
//! of the metastore's signer: the crates share no code across planes.

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

pub struct SigningKey<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub session_token: Option<&'a str>,
    pub region: &'a str,
    pub service: &'a str,
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let Ok(mut m) = HmacSha256::new_from_slice(key) else {
        unreachable!("HMAC accepts keys of any length");
    };
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// RFC 3986 encoding as SigV4 requires (unreserved characters kept).
pub fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '~')
            || (keep_slash && c == '/')
        {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The parts of an HTTP request that are signed. `extra` are headers the
/// caller sends and wants signed (lower-case names), e.g. content-type.
pub struct SignedRequest<'a> {
    pub method: &'a str,
    pub url: &'a reqwest::Url,
    pub extra: &'a [(&'a str, &'a str)],
    pub payload: &'a [u8],
}

/// Sorted header list (host, content hash, date, token, extras).
fn signed_headers(
    req: &SignedRequest<'_>,
    key: &SigningKey<'_>,
    amz_date: &str,
    payload_hash: &str,
) -> Vec<(String, String)> {
    let host = match req.url.port() {
        Some(p) => format!("{}:{p}", req.url.host_str().unwrap_or_default()),
        None => req.url.host_str().unwrap_or_default().to_string(),
    };
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), host),
        ("x-amz-content-sha256".into(), payload_hash.to_string()),
        ("x-amz-date".into(), amz_date.to_string()),
    ];
    if let Some(t) = key.session_token {
        headers.push(("x-amz-security-token".into(), t.to_string()));
    }
    for (k, v) in req.extra {
        headers.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    headers.sort();
    headers
}

fn canonical_query(url: &reqwest::Url) -> String {
    let mut query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (uri_encode(&k, false), uri_encode(&v, false)))
        .collect();
    query.sort();
    query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// The canonical request and the signed-headers list.
fn canonical_request(
    req: &SignedRequest<'_>,
    headers: &[(String, String)],
    payload_hash: &str,
) -> (String, String) {
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed = headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let path = if req.url.path().is_empty() {
        "/"
    } else {
        req.url.path()
    };
    let canonical = format!(
        "{}\n{path}\n{}\n{canonical_headers}\n{signed}\n{payload_hash}",
        req.method,
        canonical_query(req.url)
    );
    (canonical, signed)
}

fn signature(key: &SigningKey<'_>, date: &str, to_sign: &str) -> String {
    let k_date = hmac(format!("AWS4{}", key.secret_key).as_bytes(), date);
    let k_region = hmac(&k_date, key.region);
    let k_service = hmac(&k_region, key.service);
    let k_signing = hmac(&k_service, "aws4_request");
    hex::encode(hmac(&k_signing, to_sign))
}

/// Headers to add to a request so it is signed.
pub fn sign(
    req: &SignedRequest<'_>,
    key: &SigningKey<'_>,
    now: DateTime<Utc>,
) -> Vec<(String, String)> {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date = now.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(req.payload);
    let headers = signed_headers(req, key, &amz_date, &payload_hash);
    let (canonical, signed) = canonical_request(req, &headers, &payload_hash);
    let scope = format!("{date}/{}/{}/aws4_request", key.region, key.service);
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical.as_bytes())
    );
    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={}",
        key.access_key,
        signature(key, &date, &to_sign)
    );
    let mut out: Vec<(String, String)> = headers.into_iter().filter(|(k, _)| k != "host").collect();
    out.retain(|(k, _)| !req.extra.iter().any(|(e, _)| e.eq_ignore_ascii_case(k)));
    out.push(("authorization".into(), auth));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_sigv4() {
        assert_eq!(uri_encode("a b/c~", true), "a%20b/c~");
        assert_eq!(uri_encode("a b/c", false), "a%20b%2Fc");
    }

    /// Known-answer test from the AWS SigV4 documentation (GET object example).
    #[test]
    fn signs_the_documented_example() {
        let url = reqwest::Url::parse("https://examplebucket.s3.amazonaws.com/test.txt").unwrap();
        let key = SigningKey {
            access_key: "AKIAIOSFODNN7EXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            session_token: None,
            region: "us-east-1",
            service: "s3",
        };
        let now = DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let req = SignedRequest {
            method: "GET",
            url: &url,
            extra: &[("range", "bytes=0-9")],
            payload: b"",
        };
        let headers = sign(&req, &key, now);
        let auth = &headers
            .iter()
            .find(|(k, _)| k == "authorization")
            .unwrap()
            .1;
        assert!(
            auth.ends_with(
                "Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
            ),
            "{auth}"
        );
    }
}
