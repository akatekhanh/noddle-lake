//! browse_only (openapi CatalogInfo, SchemaInfo, TableInfo, UcObjectBase;
//! architecture.yaml#web_app.access_cues): the caller sees an object only
//! through BROWSE or READ METADATA, without the usage path to what it holds.
//!
//! Unity Catalog's rule, as business-spec privileges state it: an object is
//! browse-only when the caller holds none of its usage or data privileges
//! (`beyond_metadata`) - USE CATALOG on a catalog; USE SCHEMA with USE
//! CATALOG on a schema; SELECT with both on a table; READ VOLUME on a
//! volume; EXECUTE on a function or model; the object's own privileges on
//! the metastore-level types - nor MANAGE (its owner, MANAGE holders on it
//! or a container, and metastore admins see it through MANAGE, never
//! browse-only). The privileges are the effective ones (the can_* relations
//! getEffectivePermissions asks, so ALL PRIVILEGES, inheritance, bindings
//! and the usage requirements apply), every row of a page in one explain
//! call. Explain describes access and decides nothing, so it is no declared
//! check (P-AUTHZ-02); the request's own checks still decide.
//!
//! A page of metastore-level objects (credentials, locations, connections)
//! first asks two questions about their metastore (`mark_objects`): who
//! manages it and reaches it from the calling workspace manages every one
//! of them, so no row needs its own questions. Each per-row question
//! resolves the metastore's attached workspaces again in OpenFGA, and with
//! higher consistency nothing is cached between rows.

use lake_kernel::application::{AppError, AppResult, Guard, PageRequest, Question};
use lake_kernel::domain::Principal;
use uuid::Uuid;

use super::catalogs::{CatalogService, MAX_TABLES, SchemasPage, Surface, TablesPage};
use super::objects::{ObjectService, ops_of};
use crate::domain::{Catalog, Privilege, Schema, SecurableKind, Table, UcObject, descriptor};

/// An object with whether the caller sees it through BROWSE only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browsed<T> {
    pub item: T,
    pub browse_only: bool,
}

impl<T> Browsed<T> {
    /// `item` with the same flag.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Browsed<U> {
        Browsed {
            item: f(self.item),
            browse_only: self.browse_only,
        }
    }
}

/// The privileges any one of which shows `kind` beyond its metadata
/// (MANAGE last). Empty for the metastore: never browse-only.
pub fn beyond_metadata(kind: SecurableKind) -> &'static [Privilege] {
    use Privilege as P;
    use SecurableKind as K;
    match kind {
        K::Metastore => &[],
        K::Catalog => &[P::UseCatalog, P::Manage],
        K::Schema => &[P::UseSchema, P::Manage],
        K::Table | K::View => &[P::Select, P::Manage],
        K::Volume => &[P::ReadVolume, P::Manage],
        K::Function | K::RegisteredModel => &[P::Execute, P::Manage],
        K::StorageCredential => &[
            P::ReadFiles,
            P::WriteFiles,
            P::CreateExternalTable,
            P::CreateExternalLocation,
            P::Manage,
        ],
        K::ExternalLocation => &[
            P::ReadFiles,
            P::WriteFiles,
            P::CreateExternalTable,
            P::CreateExternalVolume,
            P::CreateManagedStorage,
            P::Manage,
        ],
        K::Connection => &[P::UseConnection, P::CreateForeignCatalog, P::Manage],
        K::ServiceCredential => &[P::Access, P::Manage],
    }
}

/// The can_* relations of `beyond_metadata(kind)`.
pub fn relations(kind: SecurableKind) -> Vec<String> {
    beyond_metadata(kind)
        .iter()
        .filter_map(|p| p.check_relation())
        .collect()
}

/// Whether the guard's caller sees each of `ids` (all of type `kind`)
/// through BROWSE only, in input order, with one explain call.
pub async fn browse_only(g: &Guard<'_>, kind: SecurableKind, ids: &[Uuid]) -> AppResult<Vec<bool>> {
    let relations = relations(kind);
    let authz = descriptor(kind).authz_type;
    let (Some(authz), false, false) = (authz, relations.is_empty(), ids.is_empty()) else {
        return Ok(vec![false; ids.len()]);
    };
    let questions: Vec<Question> = ids
        .iter()
        .flat_map(|id| {
            relations
                .iter()
                .map(move |r| Question::new(r.clone(), authz, *id))
        })
        .collect();
    let answers = g.explain(&g.principal().name, &questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal(format!(
            "browse_only: {} answers to {} questions",
            answers.len(),
            questions.len()
        )));
    }
    Ok(answers
        .chunks(relations.len())
        .map(|held| !held.iter().any(|h| *h))
        .collect())
}

/// `items` (all of type `kind`) with their flags, in order.
pub async fn mark<T>(
    g: &Guard<'_>,
    kind: SecurableKind,
    items: Vec<T>,
    id: impl Fn(&T) -> Uuid,
) -> AppResult<Vec<Browsed<T>>> {
    let ids: Vec<Uuid> = items.iter().map(&id).collect();
    let flags = browse_only(g, kind, &ids).await?;
    Ok(items
        .into_iter()
        .zip(flags)
        .map(|(item, browse_only)| Browsed { item, browse_only })
        .collect())
}

/// One item with its flag.
pub async fn mark_one<T>(
    g: &Guard<'_>,
    kind: SecurableKind,
    item: T,
    id: Uuid,
) -> AppResult<Browsed<T>> {
    let flags = browse_only(g, kind, &[id]).await?;
    Ok(Browsed {
        item,
        browse_only: flags.first().copied().unwrap_or(false),
    })
}

/// A page of browsed items and the next page's token.
pub type BrowsedPage<T> = (Vec<Browsed<T>>, Option<String>);

/// The Unity Catalog reads with browse_only: the same checks as their plain
/// forms (one guard, one workspace gate), then one explain per page.
impl CatalogService {
    /// listCatalogs with browse_only.
    pub async fn list_catalogs_browsed(
        &self,
        p: &Principal,
        page: PageRequest,
    ) -> AppResult<BrowsedPage<Catalog>> {
        let g = self.core.guard("listCatalogs", p).await?;
        let (items, next) = self.catalogs_in(&g, page).await?;
        Ok((
            mark(&g, SecurableKind::Catalog, items, |c| c.id).await?,
            next,
        ))
    }

    /// getCatalog with browse_only.
    pub async fn get_catalog_browsed(
        &self,
        p: &Principal,
        name: &str,
    ) -> AppResult<Browsed<Catalog>> {
        let g = self.core.guard("getCatalog", p).await?;
        let c = self.catalog_in(&g, name).await?;
        let id = c.id;
        mark_one(&g, SecurableKind::Catalog, c, id).await
    }

    /// listSchemas with browse_only.
    pub async fn list_schemas_browsed(
        &self,
        p: &Principal,
        catalog: &str,
        page: PageRequest,
    ) -> AppResult<BrowsedPage<Schema>> {
        let req = SchemasPage {
            op: "listSchemas",
            surface: Surface::UnityCatalog,
            catalog,
            page,
        };
        let g = self.core.guard(req.op, p).await?;
        let (items, next) = self.schemas_in(&g, req).await?;
        Ok((
            mark(&g, SecurableKind::Schema, items, |s| s.id).await?,
            next,
        ))
    }

    /// getSchema with browse_only.
    pub async fn get_schema_browsed(
        &self,
        p: &Principal,
        full_name: &str,
    ) -> AppResult<Browsed<Schema>> {
        let g = self.core.guard("getSchema", p).await?;
        let s = self.schema_in(&g, full_name).await?;
        let id = s.id;
        mark_one(&g, SecurableKind::Schema, s, id).await
    }

    /// listTables with browse_only.
    pub async fn list_tables_browsed(
        &self,
        p: &Principal,
        catalog: &str,
        schema: &str,
        page: PageRequest,
    ) -> AppResult<BrowsedPage<Table>> {
        let req = TablesPage {
            op: "listTables",
            surface: Surface::UnityCatalog,
            catalog,
            schema,
            page,
            server_max: MAX_TABLES,
        };
        let g = self.core.guard(req.op, p).await?;
        let (items, next) = self.tables_in(&g, req).await?;
        Ok((mark(&g, SecurableKind::Table, items, |t| t.id).await?, next))
    }

    /// getTable with browse_only.
    pub async fn get_table_browsed(
        &self,
        p: &Principal,
        full_name: &str,
    ) -> AppResult<Browsed<Table>> {
        let g = self.core.guard("getTable", p).await?;
        let t = self.table_in(&g, full_name).await?;
        let id = t.id;
        mark_one(&g, SecurableKind::Table, t, id).await
    }
}

impl ObjectService {
    /// list* of a phase-9 type with browse_only.
    pub async fn list_browsed(
        &self,
        p: &Principal,
        kind: SecurableKind,
        at: (Option<&str>, Option<&str>),
        page: PageRequest,
    ) -> AppResult<BrowsedPage<UcObject>> {
        let g = self.core.guard(ops_of(kind)?.list, p).await?;
        let (items, next) = self.list_in(&g, kind, at, page).await?;
        Ok((mark_objects(&g, kind, items).await?, next))
    }

    /// get* of a phase-9 type with browse_only.
    pub async fn get_browsed(
        &self,
        p: &Principal,
        kind: SecurableKind,
        name: &str,
    ) -> AppResult<Browsed<UcObject>> {
        let g = self.core.guard(ops_of(kind)?.get, p).await?;
        let o = self.get_in(&g, kind, name).await?;
        let mut marked = mark_objects(&g, kind, vec![o]).await?;
        marked
            .pop()
            .ok_or_else(|| AppError::internal("browse_only: the object was not marked"))
    }
}

/// The metastore-level types (parent: the metastore) whose MANAGE
/// authz/model.fga derives from the metastore's admins: `i_manage: ... or
/// admin from parent`, `can_manage: i_manage and acting`, `acting: acting
/// from parent` (guarded by the test below).
pub const METASTORE_OBJECTS: [SecurableKind; 4] = [
    SecurableKind::StorageCredential,
    SecurableKind::ExternalLocation,
    SecurableKind::Connection,
    SecurableKind::ServiceCredential,
];

/// The metastore questions that settle a page of METASTORE_OBJECTS: MANAGE
/// (`can_manage: admin`) and READ METADATA (`can_read_metadata:
/// i_read_metadata and acting`) on the metastore mean the caller is its
/// admin and acts in a workspace attached to it, so it holds MANAGE on
/// every object the metastore holds.
pub const METASTORE_MANAGER: [Privilege; 2] = [Privilege::Manage, Privilege::ReadMetadata];

/// The one metastore of `items` when they are METASTORE_OBJECTS of it.
fn metastore_of(kind: SecurableKind, items: &[UcObject]) -> Option<uuid::Uuid> {
    if !METASTORE_OBJECTS.contains(&kind) {
        return None;
    }
    let first = items.first()?.parent.metastore_id;
    (items.iter().all(|o| o.parent.metastore_id == first)).then_some(first)
}

/// Whether the guard's caller manages metastore `id` from the calling
/// workspace (METASTORE_MANAGER), in one explain call.
async fn manages_metastore(g: &Guard<'_>, id: uuid::Uuid) -> AppResult<bool> {
    let Some(authz) = descriptor(SecurableKind::Metastore).authz_type else {
        return Ok(false);
    };
    let questions: Vec<Question> = (METASTORE_MANAGER.iter())
        .filter_map(|p| p.check_relation())
        .map(|r| Question::new(r, authz, id))
        .collect();
    let answers = g.explain(&g.principal().name, &questions).await?;
    if answers.len() != questions.len() {
        return Err(AppError::internal(format!(
            "browse_only: {} answers to {} metastore questions",
            answers.len(),
            questions.len()
        )));
    }
    Ok(answers.iter().all(|held| *held))
}

/// Phase-9 objects of `kind` with their flags, in order: none is
/// browse-only to a manager of their metastore (METASTORE_OBJECTS only);
/// otherwise every row is asked as `mark` asks it.
pub async fn mark_objects(
    g: &Guard<'_>,
    kind: SecurableKind,
    items: Vec<UcObject>,
) -> AppResult<Vec<Browsed<UcObject>>> {
    if let Some(metastore) = metastore_of(kind, &items)
        && manages_metastore(g, metastore).await?
    {
        let managed = |item| Browsed {
            item,
            browse_only: false,
        };
        return Ok(items.into_iter().map(managed).collect());
    }
    mark(g, kind, items, |o| o.id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_browsable_type_names_manage_and_a_usage_privilege() {
        for kind in SecurableKind::ALL {
            let ps = beyond_metadata(kind);
            if kind == SecurableKind::Metastore {
                assert!(ps.is_empty());
                continue;
            }
            assert_eq!(ps.last(), Some(&Privilege::Manage), "{kind:?}");
            assert!(ps.len() >= 2, "{kind:?}");
            // Metadata privileges never lift browse_only.
            for p in ps {
                assert!(
                    !matches!(
                        p,
                        Privilege::Browse | Privilege::ReadMetadata | Privilege::AllPrivileges
                    ),
                    "{kind:?}: {p:?}"
                );
            }
        }
    }

    /// `define <relation>: <rewrite>` of `ty` in authz/model.fga.
    fn rewrite(model: &str, ty: &str, relation: &str) -> String {
        let block = model
            .split("\ntype ")
            .find(|b| b.lines().next() == Some(ty))
            .unwrap_or_else(|| panic!("no type {ty} in authz/model.fga"));
        let define = format!("define {relation}: ");
        block
            .lines()
            .find_map(|l| l.trim().strip_prefix(&define))
            .unwrap_or_else(|| panic!("no {ty}#{relation} in authz/model.fga"))
            .to_string()
    }

    /// The model facts mark_objects stands on: MANAGE and READ METADATA on
    /// the metastore mean its admin acting in an attached workspace, and
    /// that admin manages every METASTORE_OBJECTS row in it.
    #[test]
    fn a_metastore_manager_manages_every_metastore_object() {
        let model = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../authz/model.fga"
        ));
        let [manage, read] = METASTORE_MANAGER.map(|p| p.check_relation().unwrap());
        assert_eq!(rewrite(model, "metastore", &manage), "admin");
        assert_eq!(
            rewrite(model, "metastore", &read),
            "i_read_metadata and acting"
        );
        for kind in METASTORE_OBJECTS {
            assert_eq!(descriptor(kind).parent, Some(SecurableKind::Metastore));
            let ty = descriptor(kind).authz_type.unwrap();
            let ty = ty.as_str();
            assert_eq!(rewrite(model, ty, "parent"), "[metastore]", "{ty}");
            assert_eq!(rewrite(model, ty, "acting"), "acting from parent", "{ty}");
            assert_eq!(rewrite(model, ty, &manage), "i_manage and acting", "{ty}");
            let i_manage = rewrite(model, ty, "i_manage");
            assert!(
                i_manage.split(" or ").any(|t| t == "admin from parent"),
                "{ty}: {i_manage}"
            );
            // MANAGE alone lifts browse_only.
            assert!(beyond_metadata(kind).contains(&Privilege::Manage), "{ty}");
        }
    }

    #[test]
    fn only_one_metastore_of_metastore_objects_is_settled_at_once() {
        use crate::domain::Parent;
        let object = |metastore| UcObject {
            id: uuid::Uuid::new_v4(),
            parent: Parent {
                metastore_id: metastore,
                catalog_id: None,
                schema_id: None,
                catalog_name: None,
                schema_name: None,
            },
            name: "o".into(),
            comment: None,
            owner_subject: "user:o".into(),
            spec: crate::domain::ObjectSpec::ServiceCredential {
                role_arn: "arn:o".into(),
            },
            audit: crate::domain::securable::Audit::new("o", chrono::Utc::now()),
        };
        let (m, other) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let same = [object(m), object(m)];
        assert_eq!(metastore_of(SecurableKind::Connection, &same), Some(m));
        assert_eq!(metastore_of(SecurableKind::Connection, &[]), None);
        let mixed = [object(m), object(other)];
        assert_eq!(metastore_of(SecurableKind::Connection, &mixed), None);
        // Schema-level objects need USE CATALOG / USE SCHEMA and reach.
        assert_eq!(metastore_of(SecurableKind::Volume, &same), None);
    }
}
