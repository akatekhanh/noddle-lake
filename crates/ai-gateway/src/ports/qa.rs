//! What Q&A spaces (phase 16) need besides the SQL assistant's ports: the
//! space as the control plane describes it for the asker (definition and
//! level, M1), and a store of conversations in the data plane (M2 - never
//! sent to the control plane).

use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::qa::{Conversation, SpaceSession};

/// The control plane's side: `POST /internal/ai/v1/qa-space-session {id}`
/// for the caller's data token (NOT_FOUND below CAN_VIEW).
#[async_trait::async_trait]
pub trait QaControl: Send + Sync {
    async fn space_session(
        &self,
        data_token: &str,
        space_id: Uuid,
    ) -> Result<SpaceSession, AiError>;
}

/// Conversations by workspace and space. A conversation is written whole.
#[async_trait::async_trait]
pub trait ConversationStore: Send + Sync {
    async fn get(
        &self,
        workspace: Uuid,
        space: Uuid,
        id: Uuid,
    ) -> Result<Option<Conversation>, AiError>;
    /// Creates or replaces it.
    async fn put(&self, c: &Conversation) -> Result<(), AiError>;
    /// Every conversation of the space, in no order.
    async fn list(&self, workspace: Uuid, space: Uuid) -> Result<Vec<Conversation>, AiError>;
}
