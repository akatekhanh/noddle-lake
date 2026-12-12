//! Object storage in hybrid mode: the agent holds the storage identities the
//! control plane must not (AC-HYB-01). `sts` mints prefix-scoped credentials
//! for verified grants; `s3` reads and writes the Iceberg metadata files the
//! metastore relays; `s3_list` lists and empties a prefix (workspace purge).

pub mod policy;
pub mod s3;
mod s3_list;
mod sigv4;
pub mod sts;

/// Text of the first `<name>...</name>` element (S3 and STS answers are flat enough).
fn xml_tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(xml[start..end].trim())
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .unwrap_or_default()
}
