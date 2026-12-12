//! PolicyRepository and PrincipalRepository: row filters, column masks and
//! the principal directory (migration 0003).

use std::collections::BTreeMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use lake_catalog::domain::{Policy, PolicyExpr, TablePolicies};
use lake_catalog::ports::PolicyRepository;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::ports::PrincipalRepository;

type PolicyRow = (String, Value, String, DateTime<Utc>);

fn policy((sql, tree, updated_by, updated_at): PolicyRow) -> AppResult<Policy> {
    let expression: PolicyExpr = serde_json::from_value(tree)
        .map_err(|e| AppError::internal(format!("stored policy tree is unreadable: {e}")))?;
    Ok(Policy {
        sql,
        expression,
        updated_by,
        updated_at,
    })
}

fn tree(p: &Policy) -> AppResult<Value> {
    serde_json::to_value(&p.expression).map_err(|e| AppError::Internal(e.into()))
}

#[async_trait]
impl PolicyRepository for PgUnitOfWork {
    async fn table_policies(&mut self, table: Uuid) -> AppResult<TablePolicies> {
        let filter: Option<PolicyRow> = sqlx::query_as(
            "SELECT expression, tree, updated_by, updated_at FROM row_filters WHERE table_id = $1",
        )
        .bind(table)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        let masks: Vec<(String, String, Value, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT column_name, expression, tree, updated_by, updated_at FROM column_masks \
             WHERE table_id = $1 ORDER BY column_name",
        )
        .bind(table)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        let mut column_masks = BTreeMap::new();
        for (column, sql, tree, by, at) in masks {
            column_masks.insert(column, policy((sql, tree, by, at))?);
        }
        Ok(TablePolicies {
            row_filter: filter.map(policy).transpose()?,
            column_masks,
        })
    }

    async fn put_row_filter(&mut self, table: Uuid, p: &Policy) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO row_filters (table_id, account_id, expression, tree, updated_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (table_id) DO UPDATE SET \
             expression = EXCLUDED.expression, tree = EXCLUDED.tree, \
             updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at",
        )
        .bind(table)
        .bind(self.tenant.account_id)
        .bind(&p.sql)
        .bind(tree(p)?)
        .bind(&p.updated_by)
        .bind(p.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_row_filter(&mut self, table: Uuid) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM row_filters WHERE table_id = $1")
            .bind(table)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn put_column_mask(&mut self, table: Uuid, column: &str, p: &Policy) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO column_masks (table_id, column_name, account_id, expression, tree, updated_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (table_id, column_name) DO UPDATE SET \
             expression = EXCLUDED.expression, tree = EXCLUDED.tree, \
             updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at",
        )
        .bind(table)
        .bind(column)
        .bind(self.tenant.account_id)
        .bind(&p.sql)
        .bind(tree(p)?)
        .bind(&p.updated_by)
        .bind(p.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_column_mask(&mut self, table: Uuid, column: &str) -> AppResult<bool> {
        let done = sqlx::query("DELETE FROM column_masks WHERE table_id = $1 AND column_name = $2")
            .bind(table)
            .bind(column)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }
}

#[async_trait]
impl PrincipalRepository for PgUnitOfWork {
    async fn record(&mut self, id: Uuid, name: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO principals (account_id, id, name) VALUES ($1, $2, $3) \
             ON CONFLICT (account_id, id) DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(id)
        .bind(name)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn name_of(&mut self, id: Uuid) -> AppResult<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT name FROM principals WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(|(name,)| name))
    }
}
