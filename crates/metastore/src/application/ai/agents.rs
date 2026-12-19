//! Agents served by endpoints (phase 17, business-spec ai.agents): a served
//! entity that names a model version of kind agent needs no hosting - the
//! AI gateway runs its definition. Endpoint creation and updates accept such
//! versions (any other model version is still NO_HOSTING), and the AI
//! channel's endpoint session sends each served agent's definition so the
//! gateway reads definitions only from here. Nothing of a run comes back.

use serde::Serialize;

use crate::domain::ai::config::EntityTarget;
use crate::domain::ai::{NO_HOSTING, ServingConfig};
use crate::ports::UnitOfWork;
use lake_catalog::application::objects::ObjectService;
use lake_catalog::domain::agent::AgentConfig;
use lake_kernel::application::{AppError, AppResult};

/// One served entity that is an agent version, as the endpoint session
/// sends it (the gateway's ServedAgent).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ServedAgent {
    /// The served entity's name in the endpoint's configuration.
    pub served_entity: String,
    /// `catalog.schema.model`.
    pub model: String,
    pub version: i64,
    pub config: AgentConfig,
}

/// The agent versions `config` serves, in entity order. A model-version
/// entity whose version is missing or not an agent is NO_HOSTING (ADR-026).
pub async fn served_agents(
    uow: &mut dyn UnitOfWork,
    config: &ServingConfig,
) -> AppResult<Vec<ServedAgent>> {
    let mut out = Vec::new();
    for e in &config.served_entities {
        let Ok(EntityTarget::ModelVersion { model }) = e.target() else {
            continue;
        };
        let version = e.entity_version.as_deref();
        let v = ObjectService::served_version(uow, model, version).await?;
        let Some((version, agent)) = v.and_then(|v| v.agent.map(|a| (v.version, a))) else {
            return Err(AppError::FailedPrecondition(NO_HOSTING.into()));
        };
        out.push(ServedAgent {
            served_entity: e.name.clone(),
            model: model.to_string(),
            version,
            config: agent,
        });
    }
    Ok(out)
}
