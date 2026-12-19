//! Q&A spaces in the data plane (phase 16, business-spec ai.qa_spaces).
//! Every request: verify the data token, then ask the control plane for
//! the space (`QaControl::space_session` - its definition and the asker's
//! level; NOT_FOUND below CAN_VIEW) with nothing of the question. CAN_RUN
//! asks and keeps its own conversations (here, in the data plane - M2);
//! CAN_EDIT runs benchmarks and reads feedback. Answering is in `ask`,
//! benchmarks in `bench`, grounding in `grounding`, the model call in
//! `generate`. The gateway never runs an answer's SQL: the browser does,
//! through the query gateway as the asker.

pub mod ask;
mod bench;
mod generate;
mod grounding;

use std::sync::Arc;

use uuid::Uuid;

use super::Clock;
use super::invoke::InvokeService;
use crate::domain::AiError;
use crate::domain::qa::{
    Conversation, FeedbackBody, Message, NewConversation, Rating, SpaceSession,
};
use crate::ports::assistant::{AssistantControl, CatalogReader};
use crate::ports::qa::{ConversationStore, QaControl};
use lake_query_gateway::application::gate::TokenGate;

pub use bench::BenchmarkAnswer;

/// Without a space endpoint or a workspace chat default.
pub const NO_ENDPOINT: &str = "FAILED_PRECONDITION: this Q&A space has no chat endpoint and the workspace has no chat default; a curator picks one in the space, or a workspace admin sets the default in Settings > AI functions.";
const NO_CONVERSATION: &str = "NOT_FOUND: no such conversation of yours in this Q&A space.";
const NO_MESSAGE: &str = "NOT_FOUND: no such message in this conversation.";

/// What the Q&A service is built from.
#[derive(Clone)]
pub struct QaDeps {
    pub gate: TokenGate,
    pub control: Arc<dyn QaControl>,
    /// The workspace's chat default and a catalog token for the caller.
    pub defaults: Arc<dyn AssistantControl>,
    pub catalog: Arc<dyn CatalogReader>,
    pub invoke: Arc<InvokeService>,
    pub store: Arc<dyn ConversationStore>,
    pub clock: Clock,
}

/// Serves Q&A spaces.
pub struct QaService {
    deps: QaDeps,
}

/// A verified caller and the space as the control plane describes it.
#[derive(Clone, Debug)]
pub(crate) struct Asker {
    pub token: String,
    pub principal_id: Uuid,
    pub workspace: Uuid,
    pub session: SpaceSession,
}

/// One rated answer, for the curators (openapi QaFeedbackItem).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedbackItem {
    pub conversation_id: Uuid,
    pub message_id: Uuid,
    pub asker: String,
    pub question: String,
    pub sql: Option<String>,
    pub trusted: bool,
    pub rating: Rating,
    pub comment: Option<String>,
    pub at: i64,
}

impl QaService {
    pub fn new(deps: QaDeps) -> Self {
        Self { deps }
    }

    fn now(&self) -> i64 {
        (self.deps.clock)()
    }

    async fn asker(&self, token: &str, space: Uuid) -> Result<Asker, AiError> {
        let claims = self.deps.gate.verify(token, self.now() / 1000)?;
        let session = self.deps.control.space_session(token, space).await?;
        Ok(Asker {
            token: token.to_string(),
            principal_id: claims.sub,
            workspace: claims.ws,
            session,
        })
    }

    /// One of the asker's own conversations; another's is NOT_FOUND.
    async fn own(&self, a: &Asker, id: Uuid) -> Result<Conversation, AiError> {
        self.deps
            .store
            .get(a.workspace, a.session.space_id, id)
            .await?
            .filter(|c| c.owner == a.principal_id)
            .ok_or_else(|| AiError::NotFound(NO_CONVERSATION.into()))
    }

    /// createQaConversation (CAN_RUN).
    pub async fn create_conversation(
        &self,
        token: &str,
        space: Uuid,
        body: &NewConversation,
    ) -> Result<Conversation, AiError> {
        let title = body.title()?;
        let a = self.asker(token, space).await?;
        a.session.may_ask()?;
        let now = self.now();
        let c = Conversation {
            id: Uuid::new_v4(),
            workspace_id: a.workspace,
            space_id: a.session.space_id,
            owner: a.principal_id,
            asker: a.session.principal.clone(),
            title,
            created_at: now,
            updated_at: now,
            messages: vec![],
        };
        self.deps.store.put(&c).await?;
        Ok(c)
    }

    /// listQaConversations: the asker's own, newest first (CAN_RUN).
    pub async fn conversations(
        &self,
        token: &str,
        space: Uuid,
    ) -> Result<Vec<Conversation>, AiError> {
        let a = self.asker(token, space).await?;
        a.session.may_ask()?;
        let mut mine: Vec<Conversation> = self
            .deps
            .store
            .list(a.workspace, a.session.space_id)
            .await?
            .into_iter()
            .filter(|c| c.owner == a.principal_id)
            .collect();
        mine.sort_by(|x, y| y.updated_at.cmp(&x.updated_at).then(y.id.cmp(&x.id)));
        Ok(mine)
    }

    /// getQaConversation (CAN_RUN, own only).
    pub async fn conversation(
        &self,
        token: &str,
        space: Uuid,
        id: Uuid,
    ) -> Result<Conversation, AiError> {
        let a = self.asker(token, space).await?;
        a.session.may_ask()?;
        self.own(&a, id).await
    }

    /// rateQaMessage: one rating per answer, the latest kept (CAN_RUN).
    pub async fn rate(
        &self,
        token: &str,
        (space, id, message): (Uuid, Uuid, Uuid),
        body: &FeedbackBody,
    ) -> Result<Message, AiError> {
        let feedback = body.feedback(self.now())?;
        let a = self.asker(token, space).await?;
        a.session.may_ask()?;
        let mut c = self.own(&a, id).await?;
        let m = c
            .messages
            .iter_mut()
            .find(|m| m.id == message)
            .ok_or_else(|| AiError::NotFound(NO_MESSAGE.into()))?;
        m.feedback = Some(feedback);
        let rated = m.clone();
        self.deps.store.put(&c).await?;
        Ok(rated)
    }

    /// listQaFeedback: every rated answer of the space, newest first
    /// (CAN_EDIT).
    pub async fn feedback(&self, token: &str, space: Uuid) -> Result<Vec<FeedbackItem>, AiError> {
        let a = self.asker(token, space).await?;
        a.session.may_curate()?;
        let all = self
            .deps
            .store
            .list(a.workspace, a.session.space_id)
            .await?;
        let mut out: Vec<FeedbackItem> = all
            .iter()
            .flat_map(|c| {
                c.messages.iter().filter_map(|m| {
                    let f = m.feedback.as_ref()?;
                    Some(FeedbackItem {
                        conversation_id: c.id,
                        message_id: m.id,
                        asker: c.asker.clone(),
                        question: m.question.clone(),
                        sql: m.sql.clone(),
                        trusted: m.trusted,
                        rating: f.rating,
                        comment: f.comment.clone(),
                        at: f.at,
                    })
                })
            })
            .collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.at));
        Ok(out)
    }

    /// The space's endpoint, else the workspace's chat default.
    async fn endpoint(&self, a: &Asker) -> Result<String, AiError> {
        match a.session.definition.chat_endpoint.as_deref().map(str::trim) {
            Some(e) if !e.is_empty() => Ok(e.to_string()),
            _ => self
                .deps
                .defaults
                .chat_default(&a.token)
                .await?
                .ok_or_else(|| AiError::FailedPrecondition(NO_ENDPOINT.into())),
        }
    }
}
