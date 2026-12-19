//! Pure authentication types and rules (no I/O, no async).

pub mod claims;
pub mod exchange;
pub mod jwk;
pub mod jws;
pub mod platform;

use lake_kernel::application::AppError;

/// Why a token or a sign-in is refused. Everything but `Denied` is
/// UNAUTHENTICATED (the token does not prove who is calling); `Denied` is
/// PERMISSION_DENIED (who is calling is known, and may not).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("malformed token: {0}")]
    Malformed(&'static str),
    #[error("the token signature does not verify")]
    Signature,
    #[error("the token is signed by an unknown key")]
    UnknownKey,
    #[error("the token is not valid: {0}")]
    Claims(&'static str),
    #[error("the token's issuer is not trusted by this account")]
    UntrustedIssuer,
    #[error("the identity provider has not verified this email")]
    UnverifiedEmail,
    #[error("{0}")]
    Denied(String),
}

impl From<AuthError> for AppError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Denied(m) => AppError::PermissionDenied(format!("PERMISSION_DENIED: {m}")),
            other => AppError::Unauthenticated(other.to_string()),
        }
    }
}

/// A lower-cased email when `raw` has the shape of one (one `@`, a
/// non-empty local part and a dotted domain, no whitespace); None otherwise.
pub fn normalize_email(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (local, domain) = raw.split_once('@')?;
    let ok = !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && raw.len() <= 254
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| raw.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_normalized_or_refused() {
        assert_eq!(
            normalize_email(" Ana@Acme.Example "),
            Some("ana@acme.example".into())
        );
        for bad in [
            "ana",
            "@acme.example",
            "ana@",
            "ana@acme",
            "a b@acme.example",
            "a@b@c.d",
            "ana@.x",
            "ana@x.",
        ] {
            assert_eq!(normalize_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn denials_are_permission_denied_and_the_rest_unauthenticated() {
        assert!(matches!(
            AppError::from(AuthError::Denied("x".into())),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            AppError::from(AuthError::UnverifiedEmail),
            AppError::Unauthenticated(_)
        ));
    }
}
