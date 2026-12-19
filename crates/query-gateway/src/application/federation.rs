//! Foreign tables in a warehouse statement (ADR-032, AC-FED-01): after the
//! statement is checked, the control plane says which of its tables are in
//! foreign catalogs (only tables the catalog's cached listing has); the
//! caller's SELECT on each and their row filters and column masks come from
//! resolvePolicies with the caller's data token (read_table); a refused
//! table refuses the statement, and governed tables are rewritten
//! (domain::federation). Each foreign catalog is then attached READ_ONLY
//! under its usual alias with the connection's password from this data
//! plane's secret store - read per statement, held only by the statement's
//! DuckDB connection, never logged - and only the other catalogs go
//! through Iceberg REST. A database instance's catalog (ADR-032 part 3) is
//! attached the same way with a read login this data plane issues
//! (`instance_reads`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use lake_worker::federation::ForeignAttach;
use uuid::Uuid;

use super::instance_reads::InstanceReads;
use super::query::{DetailedError, QueryError};
use crate::domain::federation::{ForeignRule, engine_name, govern};
use crate::domain::secrets::Namespace;
use crate::domain::statement::{CheckedStatement, alias};
use crate::ports::PolicySource;
use crate::ports::foreign::{ForeignConnection, ForeignReads};
use crate::ports::secrets::SecretStore;
use crate::ports::warehouse::ControlPlane;

/// The secret option that holds a connection's password.
pub const PASSWORD_OPTION: &str = "password";

/// What federated reads need besides the statement service's ports.
#[derive(Clone)]
pub struct Federation {
    pub policies: Arc<dyn PolicySource>,
    /// This data plane's secret store; None when it stores no secrets.
    pub secrets: Option<Arc<dyn SecretStore>>,
    /// Read logins on database instances; None without operational Postgres.
    pub instances: Option<Arc<InstanceReads>>,
}

/// A foreign catalog's attachment under `alias`: the connection's password
/// from the secret store, or a read login on a database instance's database.
pub(super) async fn foreign_attach(
    alias: &str,
    c: &ForeignConnection,
    secrets: Option<&Arc<dyn SecretStore>>,
    instances: Option<&Arc<InstanceReads>>,
) -> Result<ForeignAttach, QueryError> {
    let invalid = |e: lake_worker::federation::FederationError| {
        QueryError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: foreign catalog {}: {e}",
            c.catalog
        ))
    };
    if c.instance_id.is_some() {
        let reads = instances.ok_or_else(|| {
            QueryError::FailedPrecondition(
                "FAILED_PRECONDITION: this data plane reads no database instances".into(),
            )
        })?;
        let login = reads.login(&c.database).await?;
        let password = Some(login.password.clone());
        return ForeignAttach::new(
            alias,
            &c.connection_type,
            &login.options(),
            &c.database,
            password,
        )
        .map_err(invalid);
    }
    let password = match secrets {
        Some(store) => {
            store
                .get(&Namespace::Connection(c.connection_id), PASSWORD_OPTION)
                .await?
        }
        None => None,
    };
    ForeignAttach::new(alias, &c.connection_type, &c.options, &c.database, password)
        .map_err(invalid)
}

/// A statement ready for the engine.
#[derive(Debug)]
pub(super) struct Prepared {
    pub sql: String,
    /// Catalogs read through Iceberg REST.
    pub catalogs: Vec<String>,
    pub foreign: Vec<ForeignAttach>,
}

fn unchanged(checked: CheckedStatement) -> Prepared {
    Prepared {
        sql: checked.sql,
        catalogs: checked.catalogs.into_iter().collect(),
        foreign: vec![],
    }
}

impl Federation {
    /// Split the statement's catalogs into lake and foreign ones, check and
    /// govern its foreign tables, and build their attachments.
    pub(super) async fn prepare(
        &self,
        control: &dyn ControlPlane,
        token: &str,
        checked: CheckedStatement,
    ) -> Result<Prepared, DetailedError> {
        if checked.tables.is_empty() {
            return Ok(unchanged(checked));
        }
        let names: Vec<String> = checked.tables.iter().cloned().collect();
        let reads = control
            .foreign_tables(token, &names)
            .await
            .map_err(QueryError::from)?;
        if reads.tables.is_empty() {
            return Ok(unchanged(checked));
        }
        let rules = self.rules(token, &reads).await?;
        let sql = govern(&checked.sql, &rules).map_err(|e| QueryError::Invalid(e.to_string()))?;
        let foreign_catalogs: BTreeSet<&str> = reads
            .connections
            .iter()
            .map(|c| c.catalog.as_str())
            .collect();
        let catalogs = checked
            .catalogs
            .iter()
            .filter(|c| !foreign_catalogs.contains(c.as_str()))
            .cloned()
            .collect();
        let mut foreign = Vec::with_capacity(reads.connections.len());
        for c in &reads.connections {
            foreign.push(self.attach(c).await?);
        }
        Ok(Prepared {
            sql,
            catalogs,
            foreign,
        })
    }

    /// SELECT on every foreign table (else PERMISSION_DENIED) and the rule
    /// of each one a policy changes for the caller, by engine name.
    async fn rules(
        &self,
        token: &str,
        reads: &ForeignReads,
    ) -> Result<BTreeMap<[String; 3], ForeignRule>, DetailedError> {
        let ids: Vec<Uuid> = reads.tables.iter().map(|t| t.table_id).collect();
        let resolved = self
            .policies
            .resolve(token, &ids)
            .await
            .map_err(QueryError::from)?;
        let by_id: BTreeMap<Uuid, _> = resolved.iter().map(|t| (t.table_id, t)).collect();
        let mut rules = BTreeMap::new();
        for t in &reads.tables {
            let Some(policy) = by_id.get(&t.table_id).filter(|r| r.select) else {
                return Err(DetailedError::no_select(&t.full_name));
            };
            if policy.row_filter.is_none() && policy.column_masks.is_empty() {
                continue;
            }
            let key = engine_name(&t.full_name).ok_or_else(|| {
                QueryError::Invalid(format!("{} is not a table name", t.full_name))
            })?;
            rules.insert(
                key,
                ForeignRule {
                    columns: t.columns.clone(),
                    row_filter: policy.row_filter.clone(),
                    column_masks: policy.column_masks.clone(),
                },
            );
        }
        Ok(rules)
    }

    /// One catalog's attachment under its usual alias.
    async fn attach(&self, c: &ForeignConnection) -> Result<ForeignAttach, QueryError> {
        foreign_attach(
            &alias(&c.catalog),
            c,
            self.secrets.as_ref(),
            self.instances.as_ref(),
        )
        .await
    }
}
