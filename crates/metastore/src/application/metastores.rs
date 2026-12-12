//! The account's metastores in the account console (openapi MetastoreInfo):
//! listMetastores, getMetastore and updateMetastore, which sets the
//! metastore admin (business-spec actors.metastore_admin; from phase 5 set
//! here, LAKE_METASTORE_ADMINS only seeds the bootstrap account) and whether
//! external engines may get credentials at all.

use std::sync::Arc;

use uuid::Uuid;

use super::Core;
use super::account::all_workspaces;
use crate::domain::{MetastoreChange, MetastoreRecord, Workspace};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult, Missing, subjects};
use lake_kernel::domain::tuple::object;
use lake_kernel::domain::{AuthzKind, Principal, PrincipalName, RelationTuple, Tenant, TupleOp};

/// A metastore with what the console shows next to it.
#[derive(Clone, Debug, PartialEq)]
pub struct MetastoreView {
    pub record: MetastoreRecord,
    pub catalog_count: i64,
    /// Every workspace of the account is attached to its one metastore.
    pub workspaces: Vec<Workspace>,
}

/// What getMetastoreSummary adds for the console (owner, region).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetastoreDetails {
    pub owner: Option<String>,
    pub region: Option<String>,
}

#[derive(Clone)]
pub struct MetastoreService {
    core: Arc<Core>,
}

async fn view(uow: &mut dyn UnitOfWork, record: MetastoreRecord) -> AppResult<MetastoreView> {
    let catalog_count = uow.metastores().catalog_count(record.id).await?;
    let workspaces = all_workspaces(uow).await?;
    Ok(MetastoreView {
        record,
        catalog_count,
        workspaces,
    })
}

async fn find(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<MetastoreRecord> {
    let missing = || AppError::not_found(Missing::Metastore, id);
    let uuid = Uuid::parse_str(id).map_err(|_| missing())?;
    uow.metastores().get(uuid).await?.ok_or_else(missing)
}

impl MetastoreService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        MetastoreService { core }
    }

    async fn admin(&self, op: &'static str, p: &Principal) -> AppResult<()> {
        let g = self.core.guard(op, p).await?;
        g.check(
            "check account ACCOUNT_ADMIN",
            AuthzKind::Account,
            p.tenant.account_id,
        )
        .await
    }

    /// listMetastores: the account's metastores by name.
    pub async fn list(&self, p: &Principal) -> AppResult<Vec<MetastoreView>> {
        self.admin("listMetastores", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut out = Vec::new();
        for record in uow.metastores().list().await? {
            out.push(view(uow.as_mut(), record).await?);
        }
        Ok(out)
    }

    /// getMetastore.
    pub async fn get(&self, p: &Principal, id: &str) -> AppResult<MetastoreView> {
        self.admin("getMetastore", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let record = find(uow.as_mut(), id).await?;
        view(uow.as_mut(), record).await
    }

    /// updateMetastore: a new owner takes the admin relation from the old
    /// one (rows and tuples in one commit).
    pub async fn update(
        &self,
        p: &Principal,
        id: &str,
        change: &MetastoreChange,
    ) -> AppResult<MetastoreView> {
        self.admin("updateMetastore", p).await?;
        if change.is_empty() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: name owner or external_access_enabled",
            ));
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let mut record = find(uow.as_mut(), id).await?;
        if let Some(owner) = &change.owner {
            let owner = PrincipalName::parse(owner)?.into_string();
            let subject = subjects::subject(uow.as_mut(), &owner).await?;
            let on = object(AuthzKind::Metastore, record.id);
            let mut ops = Vec::new();
            if let Some(old) = record.owner_subject.take().filter(|o| *o != subject) {
                ops.push(TupleOp::Delete(RelationTuple::new(
                    old,
                    "admin",
                    on.clone(),
                )));
            }
            ops.push(TupleOp::Write(RelationTuple::new(
                subject.clone(),
                "admin",
                on,
            )));
            uow.outbox().enqueue(&ops).await?;
            record.owner = Some(owner);
            record.owner_subject = Some(subject);
        }
        if let Some(enabled) = change.external_access_enabled {
            record.external_access_enabled = enabled;
        }
        record.updated_at = Some(self.core.now());
        uow.metastores().save(&record).await?;
        let out = view(uow.as_mut(), record).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(out)
    }

    /// Not an operation: owner and region of metastore `id` for
    /// getMetastoreSummary, after its own checks passed.
    pub async fn details(&self, tenant: Tenant, id: Uuid) -> AppResult<MetastoreDetails> {
        let mut uow = self.core.begin(tenant).await?;
        let record = uow.metastores().get(id).await?;
        Ok(
            record.map_or_else(MetastoreDetails::default, |r| MetastoreDetails {
                owner: r.owner,
                region: r.region,
            }),
        )
    }

    /// Not an operation: whether external engines may get credentials in
    /// the account's metastore (MetastoreInfo.external_access_enabled).
    pub async fn external_access(&self, tenant: Tenant) -> AppResult<bool> {
        external_access(&self.core, tenant).await
    }
}

/// Whether the account's metastores allow external credentials (all of
/// them must; an account has one).
pub(crate) async fn external_access(core: &Core, tenant: Tenant) -> AppResult<bool> {
    let mut uow = core.begin(tenant).await?;
    Ok(uow
        .metastores()
        .list()
        .await?
        .iter()
        .all(|m| m.external_access_enabled))
}
