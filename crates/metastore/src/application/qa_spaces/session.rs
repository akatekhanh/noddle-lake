//! The AI gateway's view of a Q&A space (phase 16): `POST
//! /internal/ai/v1/qa-space-session {id}` with the asker's data token. The
//! gateway gets the whole definition (it matches trusted queries and builds
//! the prompt from the instructions; it never shows curation material to
//! a caller below CAN_EDIT) and the asker's level, and decides CAN_RUN and
//! CAN_EDIT itself. Below CAN_VIEW the space is NOT_FOUND. Nothing of the
//! question goes into this call.

use uuid::Uuid;

use super::{QaSpaceService, acl::ASKED, load};
use crate::application::gateway::TokenCaller;
use crate::domain::qa_spaces::{Definition, QaSpaceLevel};
use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple};
use lake_kernel::ports::Consistency;

/// What the AI gateway needs to serve one call on a space.
#[derive(Clone, Debug, PartialEq)]
pub struct QaSpaceSession {
    pub principal: String,
    pub space_id: Uuid,
    pub level: QaSpaceLevel,
    pub definition: Definition,
}

impl QaSpaceService {
    /// The space `id` and the token principal's level on it.
    pub async fn session(&self, caller: TokenCaller, id: &str) -> AppResult<QaSpaceSession> {
        let mut uow = self.core.begin(caller.tenant).await?;
        let principal = uow
            .principals()
            .name_of(caller.principal_id)
            .await?
            .ok_or_else(|| {
                AppError::Unauthenticated("the data token names an unknown principal".into())
            })?;
        let space = load(uow.as_mut(), id).await?;
        let level = if space.owner == principal {
            Some(QaSpaceLevel::IsOwner)
        } else {
            self.highest(caller, &principal, space.id).await?
        };
        let Some(level) = level else {
            return Err(AppError::not_found(Missing::Object("Q&A space"), id));
        };
        Ok(QaSpaceSession {
            principal,
            space_id: space.id,
            level,
            definition: space.definition,
        })
    }

    /// The highest level `name` holds on the space, asked of the authorizer
    /// as the token's principal calling from the token's workspace.
    async fn highest(
        &self,
        caller: TokenCaller,
        name: &str,
        id: Uuid,
    ) -> AppResult<Option<QaSpaceLevel>> {
        let context = [RelationTuple::caller(name, caller.tenant.workspace_id)];
        for level in ASKED {
            let tuple = RelationTuple::new(
                user(name),
                level.check_relation(),
                object(AuthzKind::QaSpace, id),
            );
            let held = self
                .core
                .deps
                .authorizer
                .check(
                    caller.tenant.account_id,
                    &tuple,
                    &context,
                    Consistency::HigherConsistency,
                )
                .await?;
            if held {
                return Ok(Some(level));
            }
        }
        Ok(None)
    }
}
