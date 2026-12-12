//! In-memory policy and principal repositories.

use std::collections::BTreeMap;

use async_trait::async_trait;
use uuid::Uuid;

use super::MemUow;
use lake_catalog::domain::{Policy, TablePolicies};
use lake_catalog::ports::PolicyRepository;
use lake_kernel::application::AppResult;
use lake_kernel::ports::PrincipalRepository;

#[async_trait]
impl PolicyRepository for MemUow {
    async fn table_policies(&mut self, table: Uuid) -> AppResult<TablePolicies> {
        let row_filter = self
            .work
            .row_filters
            .iter()
            .find(|(t, _)| *t == table)
            .map(|(_, p)| p.clone());
        let mut column_masks = BTreeMap::new();
        for (t, column, p) in &self.work.masks {
            if *t == table {
                column_masks.insert(column.clone(), p.clone());
            }
        }
        Ok(TablePolicies {
            row_filter,
            column_masks,
        })
    }
    async fn put_row_filter(&mut self, table: Uuid, policy: &Policy) -> AppResult<()> {
        self.work.row_filters.retain(|(t, _)| *t != table);
        self.work.row_filters.push((table, policy.clone()));
        Ok(())
    }
    async fn delete_row_filter(&mut self, table: Uuid) -> AppResult<bool> {
        let before = self.work.row_filters.len();
        self.work.row_filters.retain(|(t, _)| *t != table);
        Ok(self.work.row_filters.len() != before)
    }
    async fn put_column_mask(
        &mut self,
        table: Uuid,
        column: &str,
        policy: &Policy,
    ) -> AppResult<()> {
        self.work
            .masks
            .retain(|(t, c, _)| !(*t == table && c == column));
        self.work
            .masks
            .push((table, column.to_string(), policy.clone()));
        Ok(())
    }
    async fn delete_column_mask(&mut self, table: Uuid, column: &str) -> AppResult<bool> {
        let before = self.work.masks.len();
        self.work
            .masks
            .retain(|(t, c, _)| !(*t == table && c == column));
        Ok(self.work.masks.len() != before)
    }
}

#[async_trait]
impl PrincipalRepository for MemUow {
    async fn record(&mut self, id: Uuid, name: &str) -> AppResult<()> {
        if !self.work.principals.iter().any(|(i, _)| *i == id) {
            self.work.principals.push((id, name.to_string()));
        }
        Ok(())
    }
    async fn name_of(&mut self, id: Uuid) -> AppResult<Option<String>> {
        Ok(self
            .work
            .principals
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, n)| n.clone()))
    }
}
