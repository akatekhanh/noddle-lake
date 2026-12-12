//! In-memory ObjectRepository (migration 0015).

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use lake_catalog::domain::{ModelVersion, ObjectSpec, SecurableKind, UcObject};
use lake_catalog::ports::{ObjectRepository, Scope};
use lake_kernel::application::{AppError, AppResult};

/// Phase-9 rows: UC objects and model versions, plus the identity rows.
#[derive(Clone, Default)]
pub struct Phase9 {
    pub objects: Vec<UcObject>,
    pub versions: Vec<ModelVersion>,
    pub identity: super::identity::IdentityRows,
}

fn key(o: &UcObject, scope: Scope) -> String {
    if scope.spans_schemas() {
        o.full_name()
    } else {
        o.name.clone()
    }
}

fn in_scope(o: &UcObject, kind: SecurableKind, scope: Scope) -> bool {
    let parent = match scope {
        Scope::Schema(id) => o.parent.schema_id == Some(id),
        Scope::Metastore(id) => o.parent.schema_id.is_none() && o.parent.metastore_id == id,
        Scope::Catalog(id) => o.parent.catalog_id == Some(id),
        Scope::Schemas(id) => o.parent.schema_id.is_some() && o.parent.metastore_id == id,
    };
    o.kind() == kind && parent
}

#[async_trait]
impl ObjectRepository for MemUow {
    async fn list_objects(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<UcObject>> {
        let mut out: Vec<UcObject> = self
            .work
            .phase9
            .objects
            .iter()
            .filter(|o| in_scope(o, kind, scope))
            .filter(|o| after.is_none_or(|a| key(o, scope).as_str() > a))
            .cloned()
            .collect();
        out.sort_by_key(|o| key(o, scope));
        out.truncate(limit);
        Ok(out)
    }

    async fn object_by_name(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        name: &str,
    ) -> AppResult<Option<UcObject>> {
        Ok(self
            .work
            .phase9
            .objects
            .iter()
            .find(|o| in_scope(o, kind, scope) && o.name == name)
            .cloned())
    }

    async fn insert_object(&mut self, object: &UcObject) -> AppResult<()> {
        let scope = match object.parent.schema_id {
            Some(s) => Scope::Schema(s),
            None => Scope::Metastore(object.parent.metastore_id),
        };
        let dup = self
            .work
            .phase9
            .objects
            .iter()
            .any(|o| in_scope(o, object.kind(), scope) && o.name == object.name);
        if dup {
            return Err(AppError::AlreadyExists(
                "ALREADY_EXISTS: duplicate name".into(),
            ));
        }
        self.work.phase9.objects.push(object.clone());
        Ok(())
    }

    async fn update_object(&mut self, object: &UcObject) -> AppResult<()> {
        if let Some(o) = self
            .work
            .phase9
            .objects
            .iter_mut()
            .find(|o| o.id == object.id)
        {
            *o = object.clone();
        }
        Ok(())
    }

    async fn delete_object(&mut self, id: Uuid) -> AppResult<()> {
        let objects = &self.work.phase9.objects;
        if objects
            .iter()
            .any(|o| o.id == id && o.spec.kind() == SecurableKind::Connection)
        {
            self.bury(format!("connection-{id}"));
        }
        self.work.phase9.objects.retain(|o| o.id != id);
        self.work.phase9.versions.retain(|v| v.model_id != id);
        Ok(())
    }

    async fn locations_using(&mut self, credential: Uuid) -> AppResult<Vec<String>> {
        Ok(self
            .work
            .phase9
            .objects
            .iter()
            .filter(|o| {
                matches!(&o.spec, ObjectSpec::ExternalLocation { credential_id, .. } if *credential_id == credential)
            })
            .map(|o| o.name.clone())
            .collect())
    }

    async fn model_versions(&mut self, model: Uuid) -> AppResult<Vec<ModelVersion>> {
        let mut out: Vec<ModelVersion> = self
            .work
            .phase9
            .versions
            .iter()
            .filter(|v| v.model_id == model)
            .cloned()
            .collect();
        out.sort_by_key(|v| std::cmp::Reverse(v.version));
        Ok(out)
    }

    async fn insert_model_version(&mut self, version: &ModelVersion) -> AppResult<()> {
        self.work.phase9.versions.push(version.clone());
        Ok(())
    }
}
