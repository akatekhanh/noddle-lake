//! Authentication use cases over the ports: the JWKS cache and ID-token
//! verifier, platform token signing, and the token exchange.

pub mod exchange;
pub mod keys;
pub mod signer;

#[cfg(test)]
mod tests;

pub use exchange::{ExchangeRequest, Issued, SubjectToken, TokenExchange};
pub use keys::{IdTokenVerifier, JwksCache};
pub use signer::{KeyRing, PlatformTokens, SigningKey, Subject};
