//! Personal access tokens (workspace_objects.tokens): hashed, shown once,
//! gated by CAN_USE on the workspace's `tokens:<workspace id>` object;
//! CAN_MANAGE (workspace admins) lists and revokes anyone's.

use chrono::Duration;
use uuid::Uuid;

use super::{IdentityService, missing, parse_id};
use crate::domain::identity::{
    MAX_PAT_SECS, PersonalToken, hash_secret, secret_matches, token_ids, token_value,
};
use lake_kernel::application::{AppError, AppResult, Guard, Question};
use lake_kernel::domain::{AuthzKind, Principal, Tenant};

/// A new token with its value (in this answer only).
pub struct NewToken {
    pub token: PersonalToken,
    pub value: String,
}

async fn manages_tokens(g: &Guard<'_>, p: &Principal) -> AppResult<bool> {
    let q = Question::new("can_manage", AuthzKind::Tokens, p.tenant.workspace_id);
    Ok(g.explain(&p.name, &[q]).await?.first() == Some(&true))
}

fn unauthenticated() -> AppError {
    AppError::Unauthenticated("invalid or expired personal access token".into())
}

impl IdentityService {
    async fn tokens_guard<'a>(
        &'a self,
        op: &'static str,
        p: &'a Principal,
    ) -> AppResult<Guard<'a>> {
        let g = self.core.guard(op, p).await?;
        g.check(
            "check tokens CAN_USE",
            AuthzKind::Tokens,
            p.tenant.workspace_id,
        )
        .await?;
        Ok(g)
    }

    /// The caller's tokens; every token of the workspace for CAN_MANAGE.
    pub async fn list_tokens(&self, p: &Principal) -> AppResult<Vec<PersonalToken>> {
        let g = self.tokens_guard("listTokens", p).await?;
        let owner = (!manages_tokens(&g, p).await?).then_some(p.name.as_str());
        let mut uow = self.core.begin(p.tenant).await?;
        uow.workspace_objects()
            .tokens(p.tenant.workspace_id, owner)
            .await
    }

    /// A token for the caller in this workspace, at most 90 days.
    pub async fn create_token(
        &self,
        p: &Principal,
        comment: Option<String>,
        lifetime_seconds: Option<i64>,
    ) -> AppResult<NewToken> {
        self.tokens_guard("createToken", p).await?;
        let secs = lifetime_seconds.unwrap_or(MAX_PAT_SECS);
        if !(60..=MAX_PAT_SECS).contains(&secs) {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: lifetime_seconds must be between 60 and {MAX_PAT_SECS}"
            )));
        }
        let id = self.core.new_id();
        let value = token_value(p.tenant.account_id, id, self.core.new_id());
        let now = self.core.now();
        let token = PersonalToken {
            id,
            workspace_id: p.tenant.workspace_id,
            owner: p.name.clone(),
            hash: hash_secret(&value),
            comment,
            created_at: now,
            expires_at: Some(now + Duration::seconds(secs)),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        uow.workspace_objects().insert_token(&token).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(NewToken { token, value })
    }

    /// Revoke one of the caller's tokens, or anyone's with CAN_MANAGE.
    pub async fn revoke_token(&self, p: &Principal, id: &str) -> AppResult<()> {
        let g = self.tokens_guard("revokeToken", p).await?;
        let uuid = parse_id("token", id)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let token = uow.workspace_objects().token(uuid).await?;
        let token = token
            .filter(|t| t.workspace_id == p.tenant.workspace_id)
            .ok_or_else(|| missing("token", id))?;
        if token.owner != p.name && !manages_tokens(&g, p).await? {
            return Err(missing("token", id));
        }
        uow.workspace_objects().delete_token(token.id).await?;
        self.core.commit(uow, p.tenant).await
    }

    /// The principal a `pat:` token stands for, in the token's workspace.
    pub async fn authenticate_pat(&self, value: &str) -> AppResult<Principal> {
        let (account, id) = token_ids(value).ok_or_else(unauthenticated)?;
        let lookup = Tenant {
            account_id: account,
            workspace_id: Uuid::nil(),
        };
        let mut uow = self.core.begin(lookup).await?;
        let token = uow.workspace_objects().token(id).await?;
        let token = token.ok_or_else(unauthenticated)?;
        let now = self.core.now();
        let live = token.expires_at.is_none_or(|e| e > now);
        if !live || !secret_matches(&format!("pat:{value}"), &token.hash) {
            return Err(unauthenticated());
        }
        let tenant = Tenant {
            account_id: account,
            workspace_id: token.workspace_id,
        };
        Ok(Principal::new(token.owner, tenant, true))
    }
}
