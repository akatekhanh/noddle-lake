//! Row filters and column masks (business-spec policies): the policy layer,
//! co-located in the metastore (architecture components.policy_layer).
//! MANAGE holders write policies here; the query gateway reads them compiled
//! per principal through resolvePolicies (`compiled`), and the storage
//! credential paths apply the access decision's policy rule before vending
//! (access::credential_policies, AC-POL-03, AC-CRED-02).

mod compiled;

use std::sync::Arc;

use uuid::Uuid;

pub(crate) use compiled::compile_for;
pub use compiled::{EXTERNAL_DENIED, MAX_RESOLVE_TABLES, NOT_INERT_DENIED, ResolvedTable};

use lake_kernel::application::{AppResult, Guard};
use lake_kernel::domain::Principal;

use super::access::{self, Target};
use super::{Core, resolve};
use crate::domain::policy::{self, TableColumns};
use crate::domain::{
    AccessPath, Policy, PolicyExpr, SecurableKind, Table, TableFullName, TablePolicies,
};
use crate::ports::CatalogUnitOfWork;

/// A table's policies as written, with the table they belong to.
#[derive(Clone, Debug, PartialEq)]
pub struct TablePolicyView {
    pub table_id: Uuid,
    pub full_name: String,
    pub policies: TablePolicies,
}

/// One change to a table's policies.
#[derive(Clone, Debug)]
enum PolicyEdit {
    SetRowFilter(String),
    RemoveRowFilter,
    SetColumnMask { column: String, sql: String },
    RemoveColumnMask(String),
}

#[derive(Clone)]
pub struct PolicyService {
    core: Arc<Core>,
}

/// The table named `full_name`, after the MANAGE check every policy operation makes.
async fn managed_table(
    g: &Guard<'_>,
    uow: &mut dyn CatalogUnitOfWork,
    full_name: &str,
) -> AppResult<Table> {
    let name = TableFullName::parse(full_name)?;
    let (_, _, t) = resolve::table_by_name(uow, &name, false).await?;
    access::require(
        g,
        AccessPath::Manage,
        Target::of(SecurableKind::Table, t.id),
    )
    .await?;
    Ok(t)
}

fn view(t: &Table, policies: TablePolicies) -> TablePolicyView {
    TablePolicyView {
        table_id: t.id,
        full_name: t.full_name(),
        policies,
    }
}

impl PolicyService {
    pub(super) fn new(core: Arc<Core>) -> Self {
        PolicyService { core }
    }

    /// getTablePolicies: the row filter and masks as written.
    pub async fn get(&self, p: &Principal, full_name: &str) -> AppResult<TablePolicyView> {
        let g = self.core.guard("getTablePolicies", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let t = managed_table(&g, uow.as_mut(), full_name).await?;
        let policies = uow.policies().table_policies(t.id).await?;
        Ok(view(&t, policies))
    }

    /// setRowFilter: set or replace the table's row filter.
    pub async fn set_row_filter(
        &self,
        p: &Principal,
        full_name: &str,
        sql: &str,
    ) -> AppResult<TablePolicyView> {
        let edit = PolicyEdit::SetRowFilter(sql.to_string());
        self.change(p, "setRowFilter", full_name, edit).await
    }

    /// removeRowFilter (idempotent).
    pub async fn remove_row_filter(
        &self,
        p: &Principal,
        full_name: &str,
    ) -> AppResult<TablePolicyView> {
        self.change(p, "removeRowFilter", full_name, PolicyEdit::RemoveRowFilter)
            .await
    }

    /// setColumnMask: set or replace the mask of one column.
    pub async fn set_column_mask(
        &self,
        p: &Principal,
        full_name: &str,
        (column, sql): (&str, &str),
    ) -> AppResult<TablePolicyView> {
        let edit = PolicyEdit::SetColumnMask {
            column: column.to_string(),
            sql: sql.to_string(),
        };
        self.change(p, "setColumnMask", full_name, edit).await
    }

    /// removeColumnMask (idempotent).
    pub async fn remove_column_mask(
        &self,
        p: &Principal,
        full_name: &str,
        column: &str,
    ) -> AppResult<TablePolicyView> {
        let edit = PolicyEdit::RemoveColumnMask(column.to_string());
        self.change(p, "removeColumnMask", full_name, edit).await
    }

    /// Apply one edit for a MANAGE holder. Policies are read per query, so the
    /// caller's next query reflects the change (AC-POL-04).
    async fn change(
        &self,
        p: &Principal,
        op: &'static str,
        full_name: &str,
        edit: PolicyEdit,
    ) -> AppResult<TablePolicyView> {
        let g = self.core.guard(op, p).await?;
        if let Ok(name) = TableFullName::parse(full_name) {
            super::system::ensure_writable(name.catalog.as_str(), p)?;
        }
        let mut uow = self.core.begin(p.tenant).await?;
        let t = managed_table(&g, uow.as_mut(), full_name).await?;
        self.apply(uow.as_mut(), p, &t, edit).await?;
        let policies = uow.policies().table_policies(t.id).await?;
        // No tuple changes: a plain commit, no outbox flush.
        uow.commit().await?;
        Ok(view(&t, policies))
    }

    fn stamp(&self, p: &Principal, sql: &str, expression: PolicyExpr) -> Policy {
        Policy {
            sql: sql.to_string(),
            expression,
            updated_by: p.name.clone(),
            updated_at: self.core.now(),
        }
    }

    async fn apply(
        &self,
        uow: &mut dyn CatalogUnitOfWork,
        p: &Principal,
        t: &Table,
        edit: PolicyEdit,
    ) -> AppResult<()> {
        let columns = TableColumns::from_iceberg_metadata(t.metadata.as_ref());
        match edit {
            PolicyEdit::SetRowFilter(sql) => {
                let tree = policy::row_filter(&sql, &columns)?;
                let row_filter = self.stamp(p, &sql, tree);
                uow.policies().put_row_filter(t.id, &row_filter).await
            }
            PolicyEdit::RemoveRowFilter => uow.policies().delete_row_filter(t.id).await.map(drop),
            PolicyEdit::SetColumnMask { column, sql } => {
                let (name, tree) = policy::column_mask(&column, &sql, &columns)?;
                let mask = self.stamp(p, &sql, tree);
                uow.policies().put_column_mask(t.id, &name, &mask).await
            }
            PolicyEdit::RemoveColumnMask(column) => {
                let name = columns
                    .resolve(&column)
                    .map_or(column.clone(), |(n, _)| n.to_string());
                uow.policies()
                    .delete_column_mask(t.id, &name)
                    .await
                    .map(drop)
            }
        }
    }
}
