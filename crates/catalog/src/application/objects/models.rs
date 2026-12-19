//! Registered model versions and aliases (business-spec securables
//! registered_model: versions are part of the model, not securables).

use lake_kernel::application::{AppError, AppResult, Missing};
use lake_kernel::domain::Principal;

use super::{ObjectService, missing, resolve_object};
use crate::application::access::{self, Target};
use crate::domain::agent::AgentConfig;
use crate::domain::objects::alias_name;
use crate::domain::{AccessPath, ModelVersion, ObjectSpec, SecurableKind};

const MODEL: SecurableKind = SecurableKind::RegisteredModel;

/// createModelVersion: where the version's files are, under the model.
#[derive(Clone, Debug)]
pub struct NewVersion {
    pub source: String,
    pub comment: Option<String>,
    pub run_id: Option<String>,
}

impl ObjectService {
    /// listModelVersions: newest first (READ METADATA on the model).
    pub async fn versions(&self, p: &Principal, model: &str) -> AppResult<Vec<ModelVersion>> {
        let g = self.core.guard("listModelVersions", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (m, _) = resolve_object(uow.as_mut(), MODEL, model).await?;
        if !access::permits(&g, AccessPath::BrowseMetadata, Target::of(MODEL, m.id)).await? {
            return Err(missing(MODEL, model));
        }
        uow.objects().model_versions(m.id).await
    }

    /// createModelVersion: the next number, PENDING_REGISTRATION; its
    /// source must lie under the model's storage location.
    pub async fn create_version(
        &self,
        p: &Principal,
        model: &str,
        req: NewVersion,
    ) -> AppResult<ModelVersion> {
        let g = self.core.guard("createModelVersion", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (m, _) = resolve_object(uow.as_mut(), MODEL, model).await?;
        access::require(&g, AccessPath::WriteTable, Target::of(MODEL, m.id)).await?;
        let base = m.spec.location().unwrap_or_default().trim_end_matches('/');
        let source = req.source.trim();
        if !source.starts_with(&format!("{base}/")) {
            return Err(AppError::invalid(format!(
                "INVALID_PARAMETER_VALUE: source must be under the model's storage location {base}/"
            )));
        }
        let latest = uow.objects().model_versions(m.id).await?;
        let version = latest.first().map_or(1, |v| v.version + 1);
        let v = ModelVersion {
            model_id: m.id,
            version,
            status: "PENDING_REGISTRATION".into(),
            source: source.to_string(),
            storage_location: format!("{base}/versions/{version}"),
            run_id: req.run_id,
            comment: req.comment,
            created_at: self.core.now(),
            created_by: p.name.clone(),
            agent: None,
        };
        uow.objects().insert_model_version(&v).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(v)
    }

    /// createAgentVersion (phase 17): the next number, READY at once, kind
    /// agent; no files (the AI gateway runs the definition).
    pub async fn create_agent_version(
        &self,
        p: &Principal,
        model: &str,
        agent: AgentConfig,
        comment: Option<String>,
    ) -> AppResult<ModelVersion> {
        let g = self.core.guard("createAgentVersion", p).await?;
        let agent = agent.validated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (m, _) = resolve_object(uow.as_mut(), MODEL, model).await?;
        access::require(&g, AccessPath::WriteTable, Target::of(MODEL, m.id)).await?;
        let base = m.spec.location().unwrap_or_default().trim_end_matches('/');
        let latest = uow.objects().model_versions(m.id).await?;
        let version = latest.first().map_or(1, |v| v.version + 1);
        let location = format!("{base}/versions/{version}");
        let v = ModelVersion {
            model_id: m.id,
            version,
            status: "READY".into(),
            source: location.clone(),
            storage_location: location,
            run_id: None,
            comment,
            created_at: self.core.now(),
            created_by: p.name.clone(),
            agent: Some(agent),
        };
        uow.objects().insert_model_version(&v).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(v)
    }

    /// The version `version` (a number, an alias, or None for the newest)
    /// of `model`, read without a check: the AI channel's endpoint session
    /// resolves the versions an endpoint serves after its own checks.
    pub async fn served_version(
        uow: &mut dyn crate::ports::CatalogUnitOfWork,
        model: &str,
        version: Option<&str>,
    ) -> AppResult<Option<ModelVersion>> {
        let (m, _) = resolve_object(uow, MODEL, model).await?;
        let versions = uow.objects().model_versions(m.id).await?;
        let wanted = match version.map(str::trim).filter(|v| !v.is_empty()) {
            None => versions.first().map(|v| v.version),
            Some(v) => match v.parse::<i64>() {
                Ok(n) => Some(n),
                Err(_) => match &m.spec {
                    ObjectSpec::RegisteredModel { aliases, .. } => aliases.get(v).copied(),
                    _ => None,
                },
            },
        };
        Ok(wanted.and_then(|n| versions.into_iter().find(|v| v.version == n)))
    }

    /// setRegisteredModelAlias: point an alias at an existing version (MANAGE).
    pub async fn set_alias(
        &self,
        p: &Principal,
        model: &str,
        alias: &str,
        version: i64,
    ) -> AppResult<(String, i64)> {
        let g = self.core.guard("setRegisteredModelAlias", p).await?;
        let alias = alias_name(alias)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (mut m, catalog) = resolve_object(uow.as_mut(), MODEL, model).await?;
        if let Some(c) = &catalog {
            crate::application::system::ensure_writable(&c.name, p)?;
        }
        access::require(&g, AccessPath::Manage, Target::of(MODEL, m.id)).await?;
        let versions = uow.objects().model_versions(m.id).await?;
        if !versions.iter().any(|v| v.version == version) {
            return Err(AppError::not_found(
                Missing::Object("model_version"),
                format!("{model} version {version}"),
            ));
        }
        if let ObjectSpec::RegisteredModel { aliases, .. } = &mut m.spec {
            aliases.insert(alias.clone(), version);
        }
        m.audit.updated_at = Some(self.core.now());
        m.audit.updated_by = Some(p.name.clone());
        uow.objects().update_object(&m).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok((alias, version))
    }

    /// deleteRegisteredModelAlias: drop an alias (MANAGE); NOT_FOUND when absent.
    pub async fn delete_alias(&self, p: &Principal, model: &str, alias: &str) -> AppResult<()> {
        let g = self.core.guard("deleteRegisteredModelAlias", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (mut m, catalog) = resolve_object(uow.as_mut(), MODEL, model).await?;
        if let Some(c) = &catalog {
            crate::application::system::ensure_writable(&c.name, p)?;
        }
        access::require(&g, AccessPath::Manage, Target::of(MODEL, m.id)).await?;
        let removed = match &mut m.spec {
            ObjectSpec::RegisteredModel { aliases, .. } => aliases.remove(alias).is_some(),
            _ => false,
        };
        if !removed {
            return Err(AppError::not_found(
                Missing::Object("model_alias"),
                format!("{model}@{alias}"),
            ));
        }
        m.audit.updated_at = Some(self.core.now());
        m.audit.updated_by = Some(p.name.clone());
        uow.objects().update_object(&m).await?;
        self.core.commit(uow, p.tenant).await
    }
}
