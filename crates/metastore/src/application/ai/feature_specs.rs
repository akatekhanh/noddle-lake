//! Feature specs (business-spec ai.feature_serving, phase 17 P17c). A spec
//! is a function securable of the schema it is created in (lake-catalog
//! ObjectSpec::FeatureSpec): listed with the schema's functions, granted
//! with EXECUTE, renamed, transferred and dropped with the function
//! operations, never callable from SQL. Creating one needs CREATE FUNCTION
//! on the schema, SELECT on every lookup table and EXECUTE on every
//! on-demand function, checked as the caller, who owns it.

use std::collections::BTreeMap;

use uuid::Uuid;

use super::AiService;
use crate::application::oltp::online::primary_keys;
use crate::domain::ai::index::current_fields;
use crate::ports::UnitOfWork;
use lake_catalog::application::objects::{missing, resolve_object};
use lake_catalog::application::{access, browse, foreign, resolve, system};
use lake_catalog::domain::feature_spec::{
    FeatureLookup, OnDemandFeature, check_bindings, check_spec, output_names,
};
use lake_catalog::domain::objects::object_name;
use lake_catalog::domain::securable::Audit;
use lake_catalog::domain::{
    AccessPath, ObjectSpec, Parent, SecurableKind, TableFullName, UcObject,
};
use lake_catalog::ports::Scope;
use lake_kernel::application::{AppError, AppResult, Guard};
use lake_kernel::domain::tuple::user;
use lake_kernel::domain::{AuthzKind, Principal, RelationTuple, TupleOp};

/// Most feature specs listFeatureSpecs answers (the operation is not paged).
pub const MAX_FEATURE_SPECS: usize = 1000;
/// Functions scanned per page while listing.
const SCAN_PAGE: usize = 500;

/// One lookup of createFeatureSpec.
#[derive(Clone, Debug, Default)]
pub struct LookupRequest {
    pub table: String,
    pub lookup_key: Vec<String>,
    pub features: Vec<String>,
    pub rename: BTreeMap<String, String>,
}

/// One on-demand function of createFeatureSpec.
#[derive(Clone, Debug, Default)]
pub struct FunctionRequest {
    pub function: String,
    pub bindings: BTreeMap<String, String>,
    pub output_name: String,
}

/// createFeatureSpec, as received.
#[derive(Clone, Debug, Default)]
pub struct CreateFeatureSpec {
    pub full_name: String,
    pub lookups: Vec<LookupRequest>,
    pub functions: Vec<FunctionRequest>,
    pub comment: Option<String>,
}

/// A feature spec as the API answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureSpecView {
    pub object: UcObject,
    pub lookups: Vec<FeatureLookup>,
    pub functions: Vec<OnDemandFeature>,
    pub browse_only: bool,
}

impl FeatureSpecView {
    /// Output names in answer order.
    pub fn outputs(&self) -> Vec<String> {
        output_names(&self.lookups, &self.functions)
    }
}

/// The view of `o` when it is a feature spec.
fn spec_view(o: UcObject, browse_only: bool) -> Option<FeatureSpecView> {
    let ObjectSpec::FeatureSpec { lookups, functions } = &o.spec else {
        return None;
    };
    Some(FeatureSpecView {
        lookups: lookups.clone(),
        functions: functions.clone(),
        object: o,
        browse_only,
    })
}

fn invalid(msg: String) -> AppError {
    AppError::invalid(format!("INVALID_PARAMETER_VALUE: {msg}"))
}

/// A lookup resolved: a feature table with matching keys and known
/// columns, SELECT checked as the caller.
async fn lookup(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    req: LookupRequest,
) -> AppResult<FeatureLookup> {
    let name = TableFullName::parse(&req.table)?;
    let (_, _, t) = resolve::table_by_name(uow, &name, false).await?;
    g.check("check table SELECT", AuthzKind::Table, t.id)
        .await?;
    let keys = primary_keys(&t.properties)
        .ok_or_else(|| invalid(format!("{} is not a feature table", t.full_name())))?;
    if keys.len() != req.lookup_key.len() {
        return Err(invalid(format!(
            "the lookup on {} needs {} lookup keys, one per primary key ({})",
            t.full_name(),
            keys.len(),
            keys.join(", ")
        )));
    }
    let fields = t.metadata.as_ref().map(current_fields).unwrap_or_default();
    if let Some(unknown) = req
        .features
        .iter()
        .find(|f| !fields.iter().any(|(n, _)| n == *f))
    {
        return Err(invalid(format!(
            "{} has no column {unknown}",
            t.full_name()
        )));
    }
    Ok(FeatureLookup {
        table: t.full_name(),
        table_id: t.id,
        lookup_key: req.lookup_key,
        features: req.features,
        rename: req.rename,
    })
}

/// An on-demand function resolved: a SQL function, EXECUTE checked as the
/// caller; with its parameter names.
async fn function(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    req: FunctionRequest,
) -> AppResult<(OnDemandFeature, Vec<String>)> {
    let (o, _) = resolve_object(uow, SecurableKind::Function, &req.function).await?;
    g.check("check function EXECUTE", AuthzKind::Function, o.id)
        .await?;
    let ObjectSpec::Function { input_params, .. } = &o.spec else {
        return Err(invalid(format!("{} is not a SQL function", o.full_name())));
    };
    let params = input_params.iter().map(|p| p.name.clone()).collect();
    let f = OnDemandFeature {
        function: o.full_name(),
        function_id: o.id,
        bindings: req.bindings,
        output_name: req.output_name,
    };
    Ok((f, params))
}

impl AiService {
    /// Register a feature spec as a function securable owned by the caller.
    pub async fn create_feature_spec(
        &self,
        p: &Principal,
        req: CreateFeatureSpec,
    ) -> AppResult<FeatureSpecView> {
        let g = self.core.guard("createFeatureSpec", p).await?;
        let name = TableFullName::parse(&req.full_name)?;
        let spec_name = object_name(name.table.as_str())?;
        system::ensure_writable(name.catalog.as_str(), p)?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (c, s) =
            resolve::schema(uow.as_mut(), name.catalog.as_str(), name.schema.as_str()).await?;
        foreign::ensure_writable(&c)?;
        g.check("check schema CREATE FUNCTION", AuthzKind::Schema, s.id)
            .await?;
        let mut lookups = Vec::with_capacity(req.lookups.len());
        for l in req.lookups {
            lookups.push(lookup(&g, uow.as_mut(), l).await?);
        }
        let (mut functions, mut params) = (Vec::new(), Vec::new());
        for f in req.functions {
            let (f, names) = function(&g, uow.as_mut(), f).await?;
            functions.push(f);
            params.push(names);
        }
        check_spec(&lookups, &functions)?;
        check_bindings(&lookups, &functions, &params)?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let o = UcObject {
            id: self.core.new_id(),
            parent: Parent {
                metastore_id: ms.id,
                catalog_id: Some(c.id),
                schema_id: Some(s.id),
                catalog_name: Some(c.name),
                schema_name: Some(s.name),
            },
            name: spec_name,
            comment: req.comment,
            owner_subject: user(&p.name),
            spec: ObjectSpec::FeatureSpec { lookups, functions },
            audit: Audit::new(&p.name, self.core.now()),
        };
        uow.objects().insert_object(&o).await?;
        let ops = [
            TupleOp::Write(RelationTuple::parent(
                AuthzKind::Function,
                o.id,
                AuthzKind::Schema,
                s.id,
            )),
            TupleOp::Write(RelationTuple::owner(&p.name, AuthzKind::Function, o.id)),
        ];
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        spec_view(o, false).ok_or_else(|| AppError::internal("feature spec lost its spec"))
    }

    /// Feature specs of the metastore the caller may browse, by full name.
    pub async fn list_feature_specs(&self, p: &Principal) -> AppResult<Vec<FeatureSpecView>> {
        let g = self.core.guard("listFeatureSpecs", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let ms = resolve::metastore(uow.as_mut()).await?;
        let mut specs = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let batch = uow
                .objects()
                .list_objects(
                    SecurableKind::Function,
                    Scope::Schemas(ms.id),
                    after.as_deref(),
                    SCAN_PAGE,
                )
                .await?;
            let done = batch.len() < SCAN_PAGE;
            after = batch.last().map(UcObject::full_name);
            specs.extend(
                batch
                    .into_iter()
                    .filter(|o| matches!(o.spec, ObjectSpec::FeatureSpec { .. })),
            );
            if done || specs.len() >= MAX_FEATURE_SPECS {
                break;
            }
        }
        specs.truncate(MAX_FEATURE_SPECS);
        let ids: Vec<Uuid> = specs.iter().map(|o| o.id).collect();
        let ok = access::visible(
            &g,
            AccessPath::BrowseMetadata,
            SecurableKind::Function,
            &ids,
        )
        .await?;
        let visible: Vec<UcObject> = specs
            .into_iter()
            .zip(ok)
            .filter_map(|(o, ok)| ok.then_some(o))
            .collect();
        let ids: Vec<Uuid> = visible.iter().map(|o| o.id).collect();
        let flags = browse::browse_only(&g, SecurableKind::Function, &ids).await?;
        Ok(visible
            .into_iter()
            .zip(flags)
            .filter_map(|(o, b)| spec_view(o, b))
            .collect())
    }

    /// One feature spec; NOT_FOUND when the caller may not read its
    /// metadata or `name` is a plain SQL function.
    pub async fn get_feature_spec(&self, p: &Principal, name: &str) -> AppResult<FeatureSpecView> {
        let g = self.core.guard("getFeatureSpec", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let (o, _) = resolve_object(uow.as_mut(), SecurableKind::Function, name).await?;
        let target = access::Target::of(SecurableKind::Function, o.id);
        if !access::permits(&g, AccessPath::BrowseMetadata, target).await? {
            return Err(missing(SecurableKind::Function, name));
        }
        let browse_only = browse::browse_only(&g, SecurableKind::Function, &[o.id])
            .await?
            .first()
            .copied()
            .unwrap_or(false);
        spec_view(o, browse_only).ok_or_else(|| {
            AppError::not_found(
                lake_kernel::application::Missing::Object("feature spec"),
                name,
            )
        })
    }
}
