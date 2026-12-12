//! Session policy builder (pure): read-only or read-write on one table prefix,
//! nothing else (P-CRED-01). STS limits inline policies to 2048 bytes (R-03).

use serde_json::json;

use lake_catalog::domain::securable::split_s3_url;
use lake_catalog::ports::Access;
use lake_kernel::application::{AppError, AppResult};

pub const MAX_POLICY_BYTES: usize = 2048;

/// The inline policy for `location` (`s3://bucket/prefix`).
pub fn session_policy(location: &str, access: Access) -> AppResult<String> {
    let (bucket, prefix) = split_s3_url(location)?;
    if prefix.is_empty() {
        return Err(AppError::invalid(
            "refusing to vend credentials for a whole bucket",
        ));
    }
    let objects = format!("arn:aws:s3:::{bucket}/{prefix}*");
    let mut object_actions = vec!["s3:GetObject"];
    if access == Access::ReadWrite {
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
        return Err(AppError::internal(format!(
            "session policy is {} bytes, over {MAX_POLICY_BYTES}",
            policy.len()
        )));
    }
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_policy_has_no_write_actions() {
        let p = session_policy("s3://lake/metastore/a/b/c", Access::Read).unwrap();
        assert!(p.contains("arn:aws:s3:::lake/metastore/a/b/c/*"));
        assert!(!p.contains("PutObject"));
        assert!(p.len() <= MAX_POLICY_BYTES);
    }

    #[test]
    fn write_policy_is_prefix_scoped_and_small() {
        let loc = format!(
            "s3://lake/metastore/{}/{}/{}",
            uuid::Uuid::nil(),
            uuid::Uuid::nil(),
            uuid::Uuid::nil()
        );
        let p = session_policy(&loc, Access::ReadWrite).unwrap();
        assert!(p.contains("PutObject"));
        assert!(p.len() <= MAX_POLICY_BYTES);
        assert!(session_policy("s3://lake", Access::Read).is_err());
    }
}
