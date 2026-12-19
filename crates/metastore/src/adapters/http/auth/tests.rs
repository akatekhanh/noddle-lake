//! Token parsing.

use super::*;

fn dev(name: &str, account: Option<&str>, workspace: Option<&str>, external: bool) -> Token {
    Token::Dev {
        name: name.into(),
        account: account.map(String::from),
        workspace: workspace.map(String::from),
        external,
    }
}

#[test]
fn dev_tokens() {
    assert_eq!(
        parse_token(Some("Bearer dev:alice")),
        Ok(dev("alice", None, None, true))
    );
    assert_eq!(
        parse_token(Some("Bearer devjob:alice@sales")),
        Ok(dev("alice", None, Some("sales"), false))
    );
    assert_eq!(
        parse_token(Some("Bearer job:abc.def")),
        Ok(Token::Job("abc.def".into()))
    );
    assert!(parse_token(Some("Bearer alice")).is_err());
    assert!(parse_token(None).is_err());
    assert!(parse_token(Some("Bearer dev:")).is_err());
    assert!(parse_token(Some("Bearer dev:alice@")).is_err());
    assert!(parse_token(Some("Bearer dev:*")).is_err());
    assert!(parse_token(Some("Bearer dev:a#member")).is_err());
    assert!(parse_token(Some("Bearer dev:system")).is_err());
    assert!(parse_token(Some("Bearer devjob:system@w")).is_err());
}

// covers("AC-TEN-01")
#[test]
fn phase_five_token_shapes() {
    assert_eq!(
        parse_token(Some("Bearer dev:ada@acme-1/sales")),
        Ok(dev("ada", Some("acme-1"), Some("sales"), true))
    );
    assert_eq!(
        parse_token(Some("Bearer devjob:ada@acme-1/")),
        Ok(dev("ada", Some("acme-1"), None, false))
    );
    assert_eq!(
        parse_token(Some("Bearer devplatform:root")),
        Ok(Token::Platform("root".into()))
    );
    assert_eq!(
        parse_token(Some("Bearer deployment:s3cr3t")),
        Ok(Token::Deployment("s3cr3t".into()))
    );
    assert!(parse_token(Some("Bearer dev:ada@Bad_Account/sales")).is_err());
    assert!(parse_token(Some("Bearer devplatform:system")).is_err());
    assert!(parse_token(Some("Bearer deployment:")).is_err());
}

/// ADR-016: a compact JWS is a platform token; a data token (two
/// segments) and anything else are not.
#[test]
fn platform_tokens_parse_as_signed() {
    let jwt = "eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJ4In0.c2ln";
    assert_eq!(
        parse_token(Some(&format!("Bearer {jwt}"))),
        Ok(Token::Signed(jwt.into()))
    );
    assert!(parse_token(Some("Bearer eyJzdWIiOiJ4In0.c2ln")).is_err());
    assert!(parse_token(Some("Bearer a.b.c")).is_err());
}
