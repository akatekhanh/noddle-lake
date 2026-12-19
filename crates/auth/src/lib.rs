//! Authentication (ADR-016, contracts/architecture.yaml code_structure
//! modules `crates/auth`): who signed in, never what they may do.
//!
//! - `domain`: compact JWS, JSON Web Keys, ID-token claim rules, platform
//!   token claims and the exchange's principal rules (business-spec
//!   identity.rules). Pure, no I/O.
//! - `ports`: the OIDC discovery and JWKS fetch (an HTTP adapter in the
//!   metastore) and the directory the exchange consults (the metastore's
//!   accounts, users, subject bindings and workspaces).
//! - `application`: the JWKS cache, the ID-token verifier, platform token
//!   signing and verification (ES256, `kid` for rotation) and the token
//!   exchange (exchangeToken, listSignInAccounts).
//!
//! No HTTP server, SQL or directory store here: the metastore passes ports.

pub mod application;
pub mod domain;
pub mod ports;
