//! Hybrid storage grants (contracts/agent.proto StorageGrant) once their
//! signature checked out, and the rules for minting credentials from them.

/// A grant the control plane signed: access to exactly one prefix until
/// `expires_at_unix_s` for one principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedGrant {
    pub principal: String,
    pub table_id: String,
    /// `s3://bucket/prefix/`
    pub location_prefix: String,
    pub write: bool,
    pub expires_at_unix_s: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GrantError {
    #[error("the storage grant is malformed")]
    Malformed,
    #[error("the storage grant signature does not verify")]
    BadSignature,
    #[error("the storage grant has expired")]
    Expired,
    #[error("the storage grant names no table prefix")]
    BadPrefix,
}

/// STS session bounds (AC-CRED-01: at most one hour).
const MIN_SESSION_SECS: i64 = 900;
const MAX_SESSION_SECS: i64 = 3600;

impl VerifiedGrant {
    /// Refuses an expired grant or one that names a whole bucket.
    pub fn check(self, now_unix_s: i64) -> Result<Self, GrantError> {
        if self.expires_at_unix_s <= now_unix_s {
            return Err(GrantError::Expired);
        }
        let (_, prefix) = split_prefix(&self.location_prefix).ok_or(GrantError::BadPrefix)?;
        if prefix.trim_matches('/').is_empty() {
            return Err(GrantError::BadPrefix);
        }
        Ok(self)
    }

    /// Bucket and key prefix (ending in `/`) of the grant.
    pub fn bucket_and_prefix(&self) -> Option<(String, String)> {
        let (bucket, prefix) = split_prefix(&self.location_prefix)?;
        let prefix = format!("{}/", prefix.trim_end_matches('/'));
        Some((bucket.to_string(), prefix))
    }

    /// Lifetime of the credentials minted for this grant: the time it has
    /// left, within the STS bounds (a session cannot be shorter than 15 min).
    pub fn session_secs(&self, now_unix_s: i64) -> u32 {
        let left = (self.expires_at_unix_s - now_unix_s).clamp(MIN_SESSION_SECS, MAX_SESSION_SECS);
        u32::try_from(left).unwrap_or(900)
    }
}

/// `s3://bucket/key...` into bucket and key.
pub fn split_prefix(location: &str) -> Option<(&str, &str)> {
    let rest = location.strip_prefix("s3://")?;
    let (bucket, key) = rest.split_once('/')?;
    (!bucket.is_empty()).then_some((bucket, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(prefix: &str, expires: i64) -> VerifiedGrant {
        VerifiedGrant {
            principal: "alice".into(),
            table_id: "t".into(),
            location_prefix: prefix.into(),
            write: false,
            expires_at_unix_s: expires,
        }
    }

    #[test]
    fn expiry_and_prefix_rules() {
        assert_eq!(
            grant("s3://lake/a/b/", 100).check(100),
            Err(GrantError::Expired)
        );
        assert_eq!(
            grant("s3://lake/", 200).check(100),
            Err(GrantError::BadPrefix)
        );
        assert_eq!(
            grant("http://x/a/", 200).check(100),
            Err(GrantError::BadPrefix)
        );
        let ok = grant("s3://lake/a/b", 200).check(100).unwrap();
        assert_eq!(
            ok.bucket_and_prefix(),
            Some(("lake".to_string(), "a/b/".to_string()))
        );
        assert_eq!(ok.session_secs(100), 900);
        assert_eq!(grant("s3://lake/a/", 100 + 3000).session_secs(100), 3000);
        assert_eq!(grant("s3://lake/a/", 100 + 9000).session_secs(100), 3600);
    }
}
