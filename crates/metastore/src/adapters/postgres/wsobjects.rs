//! WorkspaceObjectRepository: personal access tokens, compute policies,
//! secret scopes and their ACL rows (migration 0016).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::{PgUnitOfWork, db_err};
use crate::domain::identity::{ObjectAclRow, PersonalToken, PolicyRecord, SecretScope};
use crate::ports::{ConnectionSecretOptions, WorkspaceObjectRepository};
use lake_kernel::application::AppResult;

type TokenRow = (
    Uuid,
    Uuid,
    String,
    String,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);
type ScopeRow = (Uuid, Uuid, String, String, DateTime<Utc>);

const TOKENS: &str = "SELECT id, workspace_id, owner, hash, comment, created_at, expires_at \
     FROM personal_access_tokens";

fn token(
    (id, workspace_id, owner, hash, comment, created_at, expires_at): TokenRow,
) -> PersonalToken {
    PersonalToken {
        id,
        workspace_id,
        owner,
        hash,
        comment,
        created_at,
        expires_at,
    }
}

fn scope((id, workspace_id, name, created_by, created_at): ScopeRow) -> SecretScope {
    SecretScope {
        id,
        workspace_id,
        name,
        created_by,
        created_at,
    }
}

#[async_trait]
impl WorkspaceObjectRepository for PgUnitOfWork {
    async fn tokens(
        &mut self,
        workspace: Uuid,
        owner: Option<&str>,
    ) -> AppResult<Vec<PersonalToken>> {
        let sql = format!(
            "{TOKENS} WHERE workspace_id = $1 AND ($2::text IS NULL OR owner = $2) \
             ORDER BY created_at, id"
        );
        let rows: Vec<TokenRow> = sqlx::query_as(&sql)
            .bind(workspace)
            .bind(owner)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(rows.into_iter().map(token).collect())
    }

    async fn token(&mut self, id: Uuid) -> AppResult<Option<PersonalToken>> {
        let row: Option<TokenRow> = sqlx::query_as(&format!("{TOKENS} WHERE id = $1"))
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(row.map(token))
    }

    async fn insert_token(&mut self, t: &PersonalToken) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO personal_access_tokens (id, account_id, workspace_id, owner, hash, comment, \
             created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(t.id)
        .bind(self.tenant.account_id)
        .bind(t.workspace_id)
        .bind(&t.owner)
        .bind(&t.hash)
        .bind(&t.comment)
        .bind(t.created_at)
        .bind(t.expires_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_token(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM personal_access_tokens WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn policies(&mut self, workspace: Uuid) -> AppResult<Vec<PolicyRecord>> {
        let rows: Vec<(Json<PolicyRecord>,)> = sqlx::query_as(
            "SELECT spec FROM compute_policies WHERE workspace_id = $1 ORDER BY name",
        )
        .bind(workspace)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(j,)| j.0).collect())
    }

    async fn policy(&mut self, id: Uuid) -> AppResult<Option<PolicyRecord>> {
        let row: Option<(Json<PolicyRecord>,)> =
            sqlx::query_as("SELECT spec FROM compute_policies WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(db_err)?;
        Ok(row.map(|(j,)| j.0))
    }

    async fn save_policy(&mut self, p: &PolicyRecord) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO compute_policies (id, account_id, workspace_id, name, spec) \
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (id) DO UPDATE SET name = $4, spec = $5",
        )
        .bind(p.id)
        .bind(self.tenant.account_id)
        .bind(p.workspace_id)
        .bind(&p.name)
        .bind(Json(p))
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_policy(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM compute_policies WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn scopes(&mut self, workspace: Uuid) -> AppResult<Vec<SecretScope>> {
        let rows: Vec<ScopeRow> = sqlx::query_as(
            "SELECT id, workspace_id, name, created_by, created_at FROM secret_scopes \
             WHERE workspace_id = $1 ORDER BY name",
        )
        .bind(workspace)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(scope).collect())
    }

    async fn scope(&mut self, id: Uuid) -> AppResult<Option<SecretScope>> {
        let row: Option<ScopeRow> = sqlx::query_as(
            "SELECT id, workspace_id, name, created_by, created_at FROM secret_scopes WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(row.map(scope))
    }

    async fn insert_scope(&mut self, s: &SecretScope) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO secret_scopes (id, account_id, workspace_id, name, created_by, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(s.id)
        .bind(self.tenant.account_id)
        .bind(s.workspace_id)
        .bind(&s.name)
        .bind(&s.created_by)
        .bind(s.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_scope(&mut self, id: Uuid) -> AppResult<()> {
        sqlx::query("DELETE FROM secret_scopes WHERE id = $1")
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn secret_keys(&mut self, scope: Uuid) -> AppResult<Vec<(String, i64)>> {
        sqlx::query_as("SELECT key, updated_at FROM secret_keys WHERE scope_id = $1 ORDER BY key")
            .bind(scope)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_err)
    }

    async fn put_secret_key(&mut self, scope: Uuid, key: &str, updated_at: i64) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO secret_keys (account_id, scope_id, key, updated_at) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (scope_id, key) DO UPDATE SET updated_at = EXCLUDED.updated_at",
        )
        .bind(self.tenant.account_id)
        .bind(scope)
        .bind(key)
        .bind(updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn delete_secret_key(&mut self, scope: Uuid, key: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM secret_keys WHERE scope_id = $1 AND key = $2")
            .bind(scope)
            .bind(key)
            .execute(&mut *self.tx)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn replace_connection_secret_options(
        &mut self,
        (connection, data_plane): (Uuid, Uuid),
        names: &[String],
        updated_at: i64,
    ) -> AppResult<()> {
        sqlx::query(
            "DELETE FROM connection_secret_options WHERE connection_id = $1 AND data_plane_id = $2",
        )
        .bind(connection)
        .bind(data_plane)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO connection_secret_options \
             (account_id, connection_id, data_plane_id, name, updated_at) \
             SELECT $1, $2, $3, name, $5 FROM unnest($4::text[]) AS name",
        )
        .bind(self.tenant.account_id)
        .bind(connection)
        .bind(data_plane)
        .bind(names)
        .bind(updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    async fn connection_secret_options(
        &mut self,
        connections: &[Uuid],
    ) -> AppResult<Vec<ConnectionSecretOptions>> {
        let rows: Vec<(Uuid, Uuid, Vec<String>, i64)> = sqlx::query_as(
            "SELECT connection_id, data_plane_id, array_agg(name ORDER BY name), max(updated_at) \
             FROM connection_secret_options WHERE connection_id = ANY($1) \
             GROUP BY connection_id, data_plane_id ORDER BY connection_id, data_plane_id",
        )
        .bind(connections)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(
                |(connection_id, data_plane_id, names, updated_at)| ConnectionSecretOptions {
                    connection_id,
                    data_plane_id,
                    names,
                    updated_at,
                },
            )
            .collect())
    }

    async fn object_acl(&mut self, object_type: &str, id: Uuid) -> AppResult<Vec<ObjectAclRow>> {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT principal, level, subject FROM workspace_object_acl \
             WHERE object_type = $1 AND object_id = $2 ORDER BY principal, level",
        )
        .bind(stored_type(object_type))
        .bind(id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|(principal, level, subject)| ObjectAclRow {
                object_type: object_type.to_string(),
                object_id: id,
                principal,
                level,
                subject,
            })
            .collect())
    }

    async fn add_object_acl(&mut self, r: &ObjectAclRow) -> AppResult<bool> {
        let done = sqlx::query(
            "INSERT INTO workspace_object_acl (account_id, object_type, object_id, principal, level, \
             subject) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(self.tenant.account_id)
        .bind(stored_type(&r.object_type))
        .bind(r.object_id)
        .bind(&r.principal)
        .bind(&r.level)
        .bind(&r.subject)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }

    async fn remove_object_acl(&mut self, r: &ObjectAclRow) -> AppResult<bool> {
        let done = sqlx::query(
            "DELETE FROM workspace_object_acl WHERE object_type = $1 AND object_id = $2 \
             AND principal = $3 AND level = $4",
        )
        .bind(stored_type(&r.object_type))
        .bind(r.object_id)
        .bind(&r.principal)
        .bind(&r.level)
        .execute(&mut *self.tx)
        .await
        .map_err(db_err)?;
        Ok(done.rows_affected() > 0)
    }
}

/// workspace_object_acl.object_type keeps the 0016 names (its CHECK); the
/// application uses the permissions API's object types.
fn stored_type(object_type: &str) -> &str {
    match object_type {
        "secret-scopes" => "secret_scope",
        "compute-policies" => "compute_policy",
        other => other,
    }
}
