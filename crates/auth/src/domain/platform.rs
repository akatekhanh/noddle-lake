//! Platform token claims (architecture.yaml web_app.auth.platform_token):
//! iss, aud, sub, acct, ws, amr, jti, iat, exp - never groups or roles.
//! Account and staff tokens differ by audience and signing key, so neither
//! is accepted where the other belongs (AC-AUTH-02).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Longest lifetime of a platform token (openapi exchangeToken expires_in).
pub const MAX_LIFETIME_SECS: i64 = 1800;

/// `typ` of the JOSE header of a platform token.
pub const TOKEN_TYPE: &str = "JWT";

/// Who a platform token is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenAudience {
    /// The account and workspace consoles and every account API.
    Account,
    /// The platform console: the /1.0/platform operations only.
    Staff,
}

impl TokenAudience {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenAudience::Account => "noddle-lake",
            TokenAudience::Staff => "noddle-lake-platform",
        }
    }

    /// The `audience` form field of exchangeToken (absent = account).
    pub fn parse(raw: Option<&str>) -> Option<Self> {
        match raw {
            None | Some("noddle-lake") => Some(TokenAudience::Account),
            Some("noddle-lake-platform") => Some(TokenAudience::Staff),
            Some(_) => None,
        }
    }
}

/// The claims of a platform token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformClaims {
    pub iss: String,
    pub aud: String,
    /// An account token: the principal id (the directory user's id). A
    /// staff token: the staff member's name.
    pub sub: String,
    /// The account (account tokens only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acct: Option<Uuid>,
    /// The calling workspace (account tokens only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<Uuid>,
    #[serde(default)]
    pub amr: Vec<String>,
    pub jti: String,
    pub iat: i64,
    pub exp: i64,
}

impl PlatformClaims {
    /// The principal id of an account token.
    pub fn principal_id(&self) -> Option<Uuid> {
        Uuid::parse_str(&self.sub).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiences_round_trip_and_refuse_others() {
        for a in [TokenAudience::Account, TokenAudience::Staff] {
            assert_eq!(TokenAudience::parse(Some(a.as_str())), Some(a));
        }
        assert_eq!(TokenAudience::parse(None), Some(TokenAudience::Account));
        assert_eq!(TokenAudience::parse(Some("other")), None);
    }

    #[test]
    fn staff_claims_omit_account_and_workspace() {
        let c = PlatformClaims {
            iss: "i".into(),
            aud: TokenAudience::Staff.as_str().into(),
            sub: "root".into(),
            acct: None,
            ws: None,
            amr: vec![],
            jti: "j".into(),
            iat: 1,
            exp: 2,
        };
        let v = serde_json::to_value(&c).unwrap();
        assert!(v.get("acct").is_none() && v.get("ws").is_none());
        assert!(v.get("groups").is_none() && v.get("roles").is_none());
    }
}
