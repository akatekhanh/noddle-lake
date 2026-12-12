//! The query gateway's service credential on the control plane's gateway
//! channel (phase 8): a short-lived HMAC token signed with the data-token key
//! the gateway and the metastore already share. Its `typ` differs from a data
//! token's, so neither passes as the other.

use serde::{Deserialize, Serialize};

/// `typ` of a gateway service token.
pub const GATEWAY_TOKEN_TYPE: &str = "gateway";
/// `aud`: the metastore's gateway channel.
pub const GATEWAY_TOKEN_AUDIENCE: &str = "lake-metastore";
/// `sub`: the query gateway.
pub const GATEWAY_SUBJECT: &str = "lake-query-gateway";
/// Longest life the metastore accepts, in seconds.
pub const GATEWAY_TOKEN_MAX_SECS: i64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayClaims {
    pub typ: String,
    pub aud: String,
    pub sub: String,
    /// Expiry, unix seconds.
    pub exp: i64,
}

impl GatewayClaims {
    pub fn new(exp: i64) -> Self {
        GatewayClaims {
            typ: GATEWAY_TOKEN_TYPE.into(),
            aud: GATEWAY_TOKEN_AUDIENCE.into(),
            sub: GATEWAY_SUBJECT.into(),
            exp,
        }
    }

    /// A gateway token, unexpired at `now`, not minted to outlive the cap.
    pub fn is_valid_at(&self, now: i64) -> bool {
        self.typ == GATEWAY_TOKEN_TYPE
            && self.aud == GATEWAY_TOKEN_AUDIENCE
            && self.sub == GATEWAY_SUBJECT
            && self.exp > now
            && self.exp <= now + GATEWAY_TOKEN_MAX_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fresh_gateway_tokens_are_valid() {
        assert!(GatewayClaims::new(160).is_valid_at(100));
        assert!(!GatewayClaims::new(100).is_valid_at(100), "expired");
        assert!(
            !GatewayClaims::new(100 + 3600).is_valid_at(100),
            "too long-lived"
        );
        let mut c = GatewayClaims::new(160);
        c.typ = "data".into();
        assert!(!c.is_valid_at(100));
    }
}
