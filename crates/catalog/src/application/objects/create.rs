//! What a create request becomes: the parent, the type's spec and the
//! objects it references (credentials, locations), checked as the caller.

use uuid::Uuid;

use lake_kernel::application::{AppError, AppResult, Guard, Question};
use lake_kernel::domain::{AuthzKind, Principal};

use super::{MAX_OBJECTS, NewObject, ObjectService, SpecRequest, resolve_object, specs};
use crate::application::access::Target;
use crate::application::resolve;
use crate::domain::objects::{VolumeType, check_location_url, in_schema};
use crate::domain::{ObjectSpec, Parent, Privilege, SecurableKind};
use crate::ports::{CatalogUnitOfWork, Scope};

impl ObjectService {
    /// The parent a new object goes under, the securable its create
    /// privilege is checked on and the root its managed storage goes under
    /// (its catalog's; empty for metastore objects).
    pub(super) async fn parent(
        &self,
        uow: &mut dyn CatalogUnitOfWork,
        p: &Principal,
        kind: SecurableKind,
        req: &NewObject,
    ) -> AppResult<(Parent, Target, String)> {
        let ms = resolve::metastore(uow).await?;
        if !in_schema(kind) {
            let parent = Parent {
                metastore_id: ms.id,
                catalog_id: None,
                schema_id: None,
                catalog_name: None,
                schema_name: None,
            };
            let target = Target::of(SecurableKind::Metastore, ms.id);
            return Ok((parent, target, String::new()));
        }
        let (Some(catalog), Some(schema)) = (&req.catalog_name, &req.schema_name) else {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: catalog_name and schema_name are required",
            ));
        };
        crate::application::system::ensure_writable(catalog, p)?;
        let (c, s) = resolve::schema(uow, catalog, schema).await?;
        crate::application::foreign::ensure_writable(&c)?;
        let root = self.core.layout.root_of(&c);
        let parent = Parent {
            metastore_id: ms.id,
            catalog_id: Some(c.id),
            schema_id: Some(s.id),
            catalog_name: Some(c.name),
            schema_name: Some(s.name),
        };
        Ok((parent, Target::of(SecurableKind::Schema, s.id), root))
    }

    /// The new object's spec, with what its type must reference checked.
    pub(super) async fn spec(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn CatalogUnitOfWork,
        (kind, id, parent, root): (SecurableKind, Uuid, &Parent, &str),
        req: &SpecRequest,
    ) -> AppResult<ObjectSpec> {
        let layout = &self.core.layout;
        Ok(match req {
            SpecRequest::Volume {
                volume_type,
                storage_location,
            } => {
                let at = storage_location.as_deref();
                self.volume(g, uow, (kind, id, parent, root), (volume_type, at))
                    .await?
            }
            SpecRequest::Function {
                input_params,
                data_type,
                routine_body,
                routine_definition,
            } => specs::function(
                input_params,
                data_type,
                routine_body.as_deref(),
                routine_definition,
            )?,
            SpecRequest::RegisteredModel => ObjectSpec::RegisteredModel {
                storage_location: layout.object_location(root, parent, kind, id),
                aliases: Default::default(),
            },
            SpecRequest::StorageCredential {
                kind,
                role_arn,
                access_key_id,
                secret_access_key,
                read_only,
            } => specs::storage_credential(
                kind,
                role_arn.as_ref(),
                access_key_id.as_ref(),
                secret_access_key.as_ref(),
                *read_only,
            )?,
            SpecRequest::ExternalLocation {
                url,
                credential_name,
                read_only,
            } => {
                self.location(g, uow, (url, credential_name, *read_only))
                    .await?
            }
            SpecRequest::Connection {
                connection_type,
                options,
            } => specs::connection(connection_type, options)?,
            SpecRequest::ServiceCredential { role_arn } => specs::service_credential(role_arn)?,
        })
    }

    /// An external location's spec: its credential exists and the caller
    /// holds CREATE EXTERNAL LOCATION on it too; its url overlaps neither
    /// the managed root nor another location.
    async fn location(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn CatalogUnitOfWork,
        (url, credential_name, read_only): (&str, &str, bool),
    ) -> AppResult<ObjectSpec> {
        let (credential, _) =
            resolve_object(uow, SecurableKind::StorageCredential, credential_name).await?;
        let on = Question::new(
            relation(Privilege::CreateExternalLocation)?,
            AuthzKind::StorageCredential,
            credential.id,
        );
        holds(g, on, "CREATE EXTERNAL LOCATION on the storage credential").await?;
        let url = location_url(uow, &self.core.layout.managed_roots(), url, None).await?;
        Ok(ObjectSpec::ExternalLocation {
            url,
            credential_id: credential.id,
            credential_name: credential.name,
            read_only,
        })
    }

    /// A volume's spec: a managed one under its schema, an external one
    /// inside an external location.
    async fn volume(
        &self,
        g: &Guard<'_>,
        uow: &mut dyn CatalogUnitOfWork,
        (kind, id, parent, root): (SecurableKind, Uuid, &Parent, &str),
        (volume_type, storage_location): (&str, Option<&str>),
    ) -> AppResult<ObjectSpec> {
        let volume_type = specs::volume_type(volume_type)?;
        let storage_location = match volume_type {
            VolumeType::Managed if storage_location.is_some() => {
                return Err(AppError::invalid(
                    "INVALID_PARAMETER_VALUE: a MANAGED volume takes no storage_location",
                ));
            }
            VolumeType::Managed => self.core.layout.object_location(root, parent, kind, id),
            VolumeType::External => {
                external_volume_location(g, uow, storage_location.unwrap_or_default()).await?
            }
        };
        Ok(ObjectSpec::Volume {
            volume_type,
            storage_location,
        })
    }
}

pub(super) fn relation(p: Privilege) -> AppResult<String> {
    p.check_relation()
        .ok_or_else(|| AppError::internal(format!("{} has no relation", p.name())))
}

/// Whether the caller holds a privilege on an object the request names
/// (not the operation's own securable), described through `explain` like
/// the workflow's compute references; PERMISSION_DENIED when not.
pub(super) async fn holds(g: &Guard<'_>, question: Question, what: &str) -> AppResult<()> {
    let caller = g.principal().name.clone();
    if g.explain(&caller, &[question]).await?.first() == Some(&true) {
        return Ok(());
    }
    Err(AppError::PermissionDenied(format!(
        "PERMISSION_DENIED: you do not have {what}."
    )))
}

/// An external volume lives inside an external location on which the
/// caller holds CREATE EXTERNAL VOLUME.
async fn external_volume_location(
    g: &Guard<'_>,
    uow: &mut dyn CatalogUnitOfWork,
    url: &str,
) -> AppResult<String> {
    let url = crate::domain::objects::normalized_url(url)?;
    let ms = resolve::metastore(uow).await?;
    let locations = uow
        .objects()
        .list_objects(
            SecurableKind::ExternalLocation,
            Scope::Metastore(ms.id),
            None,
            MAX_OBJECTS,
        )
        .await?;
    let inside = locations
        .iter()
        .find(|l| l.spec.location().is_some_and(|base| url.starts_with(base)));
    let Some(location) = inside else {
        return Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: {url} is inside no external location"
        )));
    };
    let on = Question::new(
        relation(Privilege::CreateExternalVolume)?,
        AuthzKind::ExternalLocation,
        location.id,
    );
    holds(g, on, "CREATE EXTERNAL VOLUME on the external location").await?;
    Ok(url.trim_end_matches('/').to_string())
}

/// A location url checked against the managed roots and every other location.
pub(super) async fn location_url(
    uow: &mut dyn CatalogUnitOfWork,
    managed_roots: &[String],
    url: &str,
    except: Option<Uuid>,
) -> AppResult<String> {
    let ms = resolve::metastore(uow).await?;
    let all = uow
        .objects()
        .list_objects(
            SecurableKind::ExternalLocation,
            Scope::Metastore(ms.id),
            None,
            MAX_OBJECTS,
        )
        .await?;
    let others = all
        .iter()
        .filter(|l| Some(l.id) != except)
        .filter_map(|l| l.spec.location().map(|u| (l.name.as_str(), u)));
    Ok(check_location_url(url, managed_roots, others)?)
}
