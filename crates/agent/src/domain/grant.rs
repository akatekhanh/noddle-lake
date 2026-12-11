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
    #[error("the storage grant expires too soon to mint credentials for it; load the table again")]
    TooShort,
    #[error("the storage grant names no table prefix")]
    BadPrefix,
}

/// STS session bounds (AC-CRED-01: at most one hour). STS backends
/// (AWS, RustFS, MinIO) refuse sessions shorter than 15 minutes, so a
/// minted credential cannot end at an arbitrary grant expiry.
const MIN_SESSION_SECS: i64 = 900;
const MAX_SESSION_SECS: i64 = 3600;
/// How long minted credentials may outlive their grant: a grant is swapped
/// only while it has at least `MIN_SESSION_SECS - MAX_OVERRUN_SECS` left.
/// Fresh grants of the shortest lifetime the control plane issues (900 s)
/// still mint for a minute after they were signed.
const MAX_OVERRUN_SECS: i64 = 60;

impl VerifiedGrant {
    /// Refuses an expired grant, one with too little time left for a
    /// minimum STS session (minted credentials would outlive it by more
    /// than `MAX_OVERRUN_SECS`), and one that names a whole bucket.
    pub fn check(self, now_unix_s: i64) -> Result<Self, GrantError> {
        let left = self.expires_at_unix_s - now_unix_s;
        if left <= 0 {
            return Err(GrantError::Expired);
        }
        if left < MIN_SESSION_SECS - MAX_OVERRUN_SECS {
            return Err(GrantError::TooShort);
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
    /// left, within the STS bounds (a session cannot be shorter than 15 min;
    /// `check` bounds what that adds past the grant's expiry).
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
            grant("s3://lake/", 1000).check(100),
            Err(GrantError::BadPrefix)
        );
        assert_eq!(
            grant("http://x/a/", 1000).check(100),
            Err(GrantError::BadPrefix)
        );
        let ok = grant("s3://lake/a/b", 1000).check(100).unwrap();
        assert_eq!(
            ok.bucket_and_prefix(),
            Some(("lake".to_string(), "a/b/".to_string()))
        );
        assert_eq!(ok.session_secs(100), 900);
        assert_eq!(grant("s3://lake/a/", 100 + 3000).session_secs(100), 3000);
        assert_eq!(grant("s3://lake/a/", 100 + 9000).session_secs(100), 3600);
    }

    #[test]
    fn a_grant_near_its_expiry_mints_nothing() {
        // Minted sessions last at least 900 s: a grant with 1 s left would
        // otherwise hand out keys for 15 more minutes, and could be
        // swapped again and again until it expired.
        assert_eq!(
            grant("s3://lake/a/", 101).check(100),
            Err(GrantError::TooShort)
        );
        assert_eq!(
            grant("s3://lake/a/", 100 + 839).check(100),
            Err(GrantError::TooShort)
        );
        let fresh = grant("s3://lake/a/", 100 + 840).check(100).unwrap();
        let overrun = 100 + i64::from(fresh.session_secs(100)) - fresh.expires_at_unix_s;
        assert!(overrun <= MAX_OVERRUN_SECS, "{overrun}");
        assert!(grant("s3://lake/a/", 100 + 900).check(100).is_ok());
    }
}
