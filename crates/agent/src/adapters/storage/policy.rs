//! Session policy for minted credentials (pure): read-only or read-write on
//! one table prefix, nothing else (P-CRED-01). STS limits inline policies to
//! 2048 bytes (R-03). Duplicated from the metastore's STS adapter on purpose:
//! a data-plane crate must not depend on the control plane's.

use serde_json::json;

pub const MAX_POLICY_BYTES: usize = 2048;

/// The inline policy for `prefix` (ending in `/`) of `bucket`.
pub fn session_policy(bucket: &str, prefix: &str, write: bool) -> Result<String, String> {
    if prefix.trim_matches('/').is_empty() {
        return Err("refusing to mint credentials for a whole bucket".into());
    }
    let objects = format!("arn:aws:s3:::{bucket}/{prefix}*");
    let mut object_actions = vec!["s3:GetObject"];
    if write {
        object_actions.extend([
            "s3:PutObject",
            "s3:DeleteObject",
            "s3:AbortMultipartUpload",
            "s3:ListMultipartUploadParts",
        ]);
    }
    let policy = json!({
        "Version": "2012-10-17",
        "Statement": [
            { "Effect": "Allow", "Action": object_actions, "Resource": [objects] },
            {
                "Effect": "Allow",
                "Action": ["s3:ListBucket"],
                "Resource": [format!("arn:aws:s3:::{bucket}")],
                "Condition": { "StringLike": { "s3:prefix": [format!("{prefix}*")] } }
            },
            { "Effect": "Allow", "Action": ["s3:GetBucketLocation"], "Resource": [format!("arn:aws:s3:::{bucket}")] }
        ]
    })
    .to_string();
    if policy.len() > MAX_POLICY_BYTES {
        return Err(format!(
            "session policy is {} bytes, over {MAX_POLICY_BYTES}",
            policy.len()
        ));
    }
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_policies_cannot_write_and_whole_buckets_are_refused() {
        let p = session_policy("lake", "metastore/a/b/t/", false).unwrap();
        assert!(p.contains("arn:aws:s3:::lake/metastore/a/b/t/*"));
        assert!(!p.contains("PutObject"));
        let w = session_policy("lake", "metastore/a/b/t/", true).unwrap();
        assert!(w.contains("PutObject"));
        assert!(session_policy("lake", "/", true).is_err());
    }
}
