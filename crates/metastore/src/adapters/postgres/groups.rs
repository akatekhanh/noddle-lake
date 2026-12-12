//! GroupRepository: account-level groups and their member rows.

use std::collections::BTreeSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::{Group, MembershipDiff};
use lake_kernel::application::AppResult;
use lake_kernel::ports::GroupDirectory;

use crate::ports::GroupRepository;

impl PgUnitOfWork {
    async fn group_members(&mut self, group: Uuid) -> AppResult<BTreeSet<String>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT principal FROM group_members WHERE group_id = $1")
                .bind(group)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(rows.into_iter().map(|(p,)| p).collect())
    }

    async fn with_members(
        &mut self,
        rows: Vec<(Uuid, String, DateTime<Utc>)>,
    ) -> AppResult<Vec<Group>> {
        let mut groups = Vec::with_capacity(rows.len());
        for (id, display_name, created_at) in rows {
            let members = self.group_members(id).await?;
            groups.push(Group {
                id,
                display_name,
                members,
                created_at,
            });
        }
        Ok(groups)
    }
}

#[async_trait]
impl GroupRepository for PgUnitOfWork {
    async fn list(&mut self, name: Option<&str>) -> AppResult<Vec<Group>> {
        let rows: Vec<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT id, display_name, created_at FROM groups WHERE ($1::text IS NULL OR display_name = $1) \
             ORDER BY display_name COLLATE \"C\"",
        )
        .bind(name)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        self.with_members(rows).await
    }

    async fn get(&mut self, id: Uuid) -> AppResult<Option<Group>> {
        let rows: Vec<(Uuid, String, DateTime<Utc>)> =
            sqlx::query_as("SELECT id, display_name, created_at FROM groups WHERE id = $1")
                .bind(id)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(self.with_members(rows).await?.into_iter().next())
    }

    async fn insert(&mut self, g: &Group) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO groups (id, account_id, display_name, created_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(g.id)
        .bind(self.tenant.account_id)
        .bind(&g.display_name)
        .bind(g.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn save(&mut self, g: &Group, diff: &MembershipDiff) -> AppResult<()> {
        sqlx::query("UPDATE groups SET display_name = $2 WHERE id = $1")
            .bind(g.id)
            .bind(&g.display_name)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        sqlx::query("DELETE FROM group_members WHERE group_id = $1 AND principal = ANY($2)")
            .bind(g.id)
            .bind(&diff.removed)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO group_members (account_id, group_id, principal) SELECT $1, $2, unnest($3::text[]) \
             ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(g.id)
        .bind(&diff.added)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM groups WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn held_by_user(&mut self, name: &str) -> AppResult<bool> {
        // A NULL subject predates migration 0007 and was resolved then; it
        // counts as a user, which only makes the refusal stricter. Jobs and
        // instances are workspace rows: RLS limits them to the calling one.
        let (held,): (bool,) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM grants WHERE principal = $1 AND coalesce(subject, 'user:') LIKE 'user:%') \
             OR EXISTS (SELECT 1 FROM workspace_members WHERE principal = $1 AND coalesce(subject, 'user:') LIKE 'user:%') \
             OR EXISTS (SELECT 1 FROM catalogs WHERE owner = $1 AND coalesce(owner_subject, 'user:') LIKE 'user:%') \
             OR EXISTS (SELECT 1 FROM schemas WHERE owner = $1) \
             OR EXISTS (SELECT 1 FROM tables WHERE owner = $1) \
             OR EXISTS (SELECT 1 FROM jobs WHERE owner = $1) \
             OR EXISTS (SELECT 1 FROM job_acl WHERE principal = $1 AND coalesce(subject, 'user:') LIKE 'user:%') \
             OR EXISTS (SELECT 1 FROM database_instances WHERE owner = $1) \
             OR EXISTS (SELECT 1 FROM database_instance_acl WHERE principal = $1 AND coalesce(subject, 'user:') LIKE 'user:%') \
             OR EXISTS (SELECT 1 FROM workflows WHERE owner = $1 OR run_as = $1) \
             OR EXISTS (SELECT 1 FROM workflow_acl WHERE principal = $1 AND coalesce(subject, 'user:') LIKE 'user:%')",
        )
        .bind(name)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(held)
    }
}

#[async_trait]
impl GroupDirectory for PgUnitOfWork {
    async fn id_by_name(&mut self, name: &str) -> AppResult<Option<Uuid>> {
        let row: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM groups WHERE display_name = $1")
            .bind(name)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(|(id,)| id))
    }
    /// Members are principal names; a member that is itself a group's name
    /// makes that group nested.
    async fn is_member(&mut self, principal: &str, group: Uuid) -> AppResult<bool> {
        let (found,): (bool,) = sqlx::query_as(
            "WITH RECURSIVE reach(id) AS ( \
                 SELECT $2::uuid \
                 UNION \
                 SELECT g.id FROM group_members m JOIN groups g ON g.display_name = m.principal \
                 JOIN reach r ON r.id = m.group_id \
             ) SELECT EXISTS (SELECT 1 FROM group_members m JOIN reach r ON r.id = m.group_id WHERE m.principal = $1)",
        )
        .bind(principal)
        .bind(group)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(found)
    }
}
