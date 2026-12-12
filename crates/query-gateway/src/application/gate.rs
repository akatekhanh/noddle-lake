//! The data-token gate every gateway use case starts with: verify the token,
//! then pick the OpenFGA store of its account, honouring the gateway's
//! account pin and the bootstrap-account fallback (as QueryService does).

use super::query::{NO_ACCOUNT, OTHER_ACCOUNT, QueryError};
use crate::domain::token::{self, DataClaims, TokenAccount};
use crate::ports::StoreRef;
use uuid::Uuid;

#[derive(Clone)]
pub struct TokenGate {
    key: Vec<u8>,
    /// The only account served, when pinned.
    account: Option<Uuid>,
    /// Whether tokens without account claims are the bootstrap account's.
    bootstrap: bool,
}

impl TokenGate {
    pub fn new(key: Vec<u8>) -> Self {
        Self {
            key,
            account: None,
            bootstrap: false,
        }
    }

    /// Serve only this account's tokens (`LAKE_GATEWAY_ACCOUNT_ID`).
    pub fn pinned_to(mut self, account: Option<Uuid>) -> Self {
        self.account = account;
        self
    }

    /// Accept tokens without account claims as the bootstrap account's.
    pub fn with_bootstrap_account(mut self, accept: bool) -> Self {
        self.bootstrap = accept;
        self
    }

    /// The verified claims; `now` is unix seconds.
    pub fn verify(&self, token: &str, now: i64) -> Result<DataClaims, QueryError> {
        Ok(token::verify(&self.key, token, now)?)
    }

    /// The OpenFGA store of the token's account, after the pin.
    pub fn store<'a>(&self, claims: &'a DataClaims) -> Result<StoreRef<'a>, QueryError> {
        match claims.account() {
            TokenAccount::Account { id, store } => match self.account {
                Some(pinned) if pinned != id => {
                    Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into()))
                }
                _ => Ok(StoreRef::Id(store)),
            },
            TokenAccount::Bootstrap if self.account.is_some() => {
                Err(QueryError::PermissionDenied(OTHER_ACCOUNT.into()))
            }
            TokenAccount::Bootstrap if self.bootstrap => Ok(StoreRef::Bootstrap),
            TokenAccount::Bootstrap => Err(QueryError::Unauthenticated(NO_ACCOUNT.into())),
        }
    }
}
