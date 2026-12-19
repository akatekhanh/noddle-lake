//! The Q&A space session over the control plane's AI channel (phase 16):
//! `POST /internal/ai/v1/qa-space-session {id}` with the caller's data
//! token. Only the space id is sent; never a question or an answer.

use serde::Deserialize;
use uuid::Uuid;

use super::control::AiChannel;
use crate::domain::AiError;
use crate::domain::qa::{Level, SpaceDefinition, SpaceSession};
use crate::ports::qa::QaControl;

#[derive(Deserialize)]
struct SessionDto {
    principal: String,
    space_id: Uuid,
    level: String,
    definition: SpaceDefinition,
}

#[async_trait::async_trait]
impl QaControl for AiChannel {
    async fn space_session(
        &self,
        data_token: &str,
        space_id: Uuid,
    ) -> Result<SpaceSession, AiError> {
        let path = "qa-space-session";
        let body = serde_json::json!({ "id": space_id });
        let d: SessionDto = self.post(path, data_token, &body).await?.ok_or_else(|| {
            AiError::Unavailable(format!("control plane {path} answered no body"))
        })?;
        let level = Level::parse(&d.level).ok_or_else(|| {
            AiError::Unavailable(format!("control plane {path} answered level {}", d.level))
        })?;
        Ok(SpaceSession {
            principal: d.principal,
            space_id: d.space_id,
            level,
            definition: d.definition,
        })
    }
}
