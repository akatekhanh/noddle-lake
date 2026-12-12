//! Stop, start and backup jobs (phase 8) against fakes of the database
//! admin and the backup storage.

use std::path::Path;
use std::sync::{Arc, Mutex};

use super::{Shared, executor, job, no_cancel};
use crate::domain::job::{JobKind, JobOutcome};
use crate::ports::{BackupStore, ProgressSink, StorageError};
use lake_oltp::ports::{DatabaseAdmin, Login, OltpError};

#[derive(Default)]
struct Calls {
    connections: Vec<(String, bool)>,
    stored: Vec<(String, Vec<u8>)>,
    deleted: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Calls>>);

#[async_trait::async_trait]
impl DatabaseAdmin for Fake {
    fn endpoint(&self) -> (String, u16) {
        ("db.invalid".into(), 5432)
    }
    async fn set_connections(&self, database: &str, allow: bool) -> Result<u64, OltpError> {
        self.0
            .lock()
            .unwrap()
            .connections
            .push((database.into(), allow));
        Ok(2)
    }
    async fn issue_login(&self, _: &Login) -> Result<(), OltpError> {
        Ok(())
    }
    async fn dump(&self, _: &str, out: &Path) -> Result<u64, OltpError> {
        std::fs::write(out, b"CREATE TABLE t ();\n")
            .map_err(|e| OltpError::Unavailable(e.to_string()))?;
        Ok(19)
    }
}

#[async_trait::async_trait]
impl BackupStore for Fake {
    async fn put(&self, key: &str, file: &Path) -> Result<(), StorageError> {
        let content = std::fs::read(file).map_err(|e| StorageError(e.to_string()))?;
        self.0.lock().unwrap().stored.push((key.into(), content));
        Ok(())
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.0.lock().unwrap().deleted.push(key.into());
        Ok(())
    }
}

struct Quiet;

impl ProgressSink for Quiet {
    fn report(&self, _: &str, _: &str, _: f64) {}
}

#[tokio::test]
async fn a_stop_refuses_connections_and_a_backup_lands_under_the_workspace() {
    let fake = Fake::default();
    let exec =
        executor(&Shared::default()).with_daily(Arc::new(fake.clone()), Arc::new(fake.clone()));
    assert!(exec.kinds().contains(&JobKind::OltpBackup));
    let mut stop = job(JobKind::OltpState);
    stop.spec.oltp_provision.as_mut().unwrap().drop = true;
    let out = exec.execute(&stop, no_cancel(), &Quiet).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let backup = job(JobKind::OltpBackup);
    let JobOutcome::Succeeded { summary } = exec.execute(&backup, no_cancel(), &Quiet).await else {
        panic!("the backup failed");
    };
    assert_eq!(summary["size_bytes"], 19);
    let named = "6f1b2c3d-0a0b-4c5d-8e9f-001122334455";
    let mut named_backup = job(JobKind::OltpBackup);
    named_backup.spec.oltp_provision.as_mut().unwrap().backup_id = named.into();
    let out = exec.execute(&named_backup, no_cancel(), &Quiet).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let calls = fake.0.lock().unwrap();
    assert_eq!(calls.connections, vec![("db_1".to_string(), false)]);
    let ws = &backup.spec.workspace_id;
    let dump = b"CREATE TABLE t ();\n".to_vec();
    assert_eq!(
        calls.stored,
        vec![
            (format!("oltp-backups/{ws}/db_1/j1.sql"), dump.clone()),
            (format!("oltp-backups/{ws}/db_1/{named}.sql"), dump),
        ],
        "an older control plane names no backup id: the job id then"
    );
}

#[tokio::test]
async fn a_deletion_removes_exactly_the_named_backup() {
    let fake = Fake::default();
    let exec =
        executor(&Shared::default()).with_daily(Arc::new(fake.clone()), Arc::new(fake.clone()));
    let backup_id = "0d6a6f5e-0f0b-4a51-8f43-2b1a1e9c7d10";
    let mut delete = job(JobKind::OltpBackup);
    let p = delete.spec.oltp_provision.as_mut().unwrap();
    p.drop = true;
    p.backup_id = backup_id.into();
    let out = exec.execute(&delete, no_cancel(), &Quiet).await;
    let JobOutcome::Succeeded { summary } = out else {
        panic!("the deletion failed: {out:?}");
    };
    assert_eq!(summary["deleted"], true);
    let key = format!(
        "oltp-backups/{}/db_1/{backup_id}.sql",
        delete.spec.workspace_id
    );
    {
        let calls = fake.0.lock().unwrap();
        assert_eq!(calls.deleted, vec![key]);
        assert!(calls.stored.is_empty(), "nothing is dumped");
    }
    delete.spec.oltp_provision.as_mut().unwrap().backup_id = "../../etc".into();
    let out = exec.execute(&delete, no_cancel(), &Quiet).await;
    assert!(
        matches!(
            out,
            JobOutcome::Failed {
                retryable: false,
                ..
            }
        ),
        "{out:?}"
    );
    assert_eq!(fake.0.lock().unwrap().deleted.len(), 1);
}

#[tokio::test]
async fn without_an_oltp_server_daily_jobs_are_not_offered() {
    let exec = executor(&Shared::default());
    assert!(!exec.kinds().contains(&JobKind::OltpState));
    let out = exec
        .execute(&job(JobKind::OltpState), no_cancel(), &Quiet)
        .await;
    assert!(
        matches!(
            out,
            JobOutcome::Failed {
                retryable: true,
                ..
            }
        ),
        "{out:?}"
    );
}

/// ADR-038 default (DB6): a job whose token names its account writes under
/// `accounts/<account>/workspaces/<workspace>/`; a deletion also removes
/// the key a backup taken before the layout change had.
#[tokio::test]
async fn backups_go_under_the_account_and_deletions_reach_the_old_layout() {
    use crate::domain::job::CatalogToken;
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let fake = Fake::default();
    let exec =
        executor(&Shared::default()).with_daily(Arc::new(fake.clone()), Arc::new(fake.clone()));
    let account = "5a1e0000-0000-4000-8000-0000000000a1";
    let claims = serde_json::json!({ "acc": account, "sub": "creator" }).to_string();
    let token = CatalogToken::new(format!("job:{}.sig", URL_SAFE_NO_PAD.encode(claims)));
    let backup_id = "0d6a6f5e-0f0b-4a51-8f43-2b1a1e9c7d10";
    let mut backup = job(JobKind::OltpBackup);
    // Its own work directory: tests run in parallel under one temp dir.
    backup.job_id = "j-layout".into();
    backup.spec.catalog_token = token;
    backup.spec.oltp_provision.as_mut().unwrap().backup_id = backup_id.into();
    let out = exec.execute(&backup, no_cancel(), &Quiet).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let mut delete = backup.clone();
    delete.spec.oltp_provision.as_mut().unwrap().drop = true;
    let out = exec.execute(&delete, no_cancel(), &Quiet).await;
    assert!(matches!(out, JobOutcome::Succeeded { .. }), "{out:?}");
    let ws = &backup.spec.workspace_id;
    let current = format!("accounts/{account}/workspaces/{ws}/oltp-backups/db_1/{backup_id}.sql");
    let calls = fake.0.lock().unwrap();
    assert_eq!(calls.stored.len(), 1);
    assert_eq!(calls.stored[0].0, current);
    assert_eq!(
        calls.deleted,
        vec![current, format!("oltp-backups/{ws}/db_1/{backup_id}.sql")]
    );
}
