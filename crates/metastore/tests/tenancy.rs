//! P-TENANT-01 in the database itself: as the service role, tenant rows are
//! invisible without the per-transaction account setting, and another
//! account's setting sees none of them. Needs the dev stack.

#![cfg(test)]

mod common;

use common::*;
use lake_metastore::domain::Tenant;
use sqlx::{Connection, Executor, PgConnection};

async fn count_as(conn: &mut PgConnection, account: Option<String>) -> i64 {
    let mut tx = conn.begin().await.unwrap();
    if let Some(a) = account {
        sqlx::query("SELECT set_config('lake.account_id', $1, true)")
            .bind(a)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM catalogs")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    n
}

#[tokio::test]
async fn row_level_security_scopes_every_read_to_the_account() {
    let srv = Server::start().await;
    let sfx = unique();
    srv.catalog(&format!("owner-{sfx}"), &sfx).await;
    let mut conn = PgConnection::connect(&srv.env.database_url).await.unwrap();
    conn.execute("SET ROLE lake_app").await.unwrap();
    assert!(count_as(&mut conn, Some(Tenant::dev().account_id.to_string())).await > 0);
    assert_eq!(count_as(&mut conn, None).await, 0, "no tenant, no rows");
    assert_eq!(
        count_as(&mut conn, Some(uuid::Uuid::new_v4().to_string())).await,
        0,
        "other tenant, no rows"
    );
    let mut tx = conn.begin().await.unwrap();
    sqlx::query("SELECT set_config('lake.account_id', $1, true)")
        .bind(Tenant::dev().account_id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let forged = sqlx::query(
        "INSERT INTO catalogs (id, account_id, metastore_id, name, storage_root, owner, created_by) \
         SELECT gen_random_uuid(), $1, id, 'forged', 's3://x/', 'x', 'x' FROM metastores LIMIT 1",
    )
    .bind(uuid::Uuid::new_v4())
    .execute(&mut *tx)
    .await;
    assert!(
        forged.is_err(),
        "WITH CHECK refuses a row for another tenant"
    );
}
