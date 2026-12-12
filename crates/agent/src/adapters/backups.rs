//! Backup storage (phase 8): object storage through the agent's own S3
//! identity, or a local directory when it has none (saas dev).

use std::path::{Path, PathBuf};

use crate::adapters::storage::s3::S3Files;
use crate::ports::{BackupStore, MetadataFiles, StorageError};

/// Backups as objects in the data plane's bucket.
pub struct S3Backups(pub S3Files);

#[async_trait::async_trait]
impl BackupStore for S3Backups {
    async fn put(&self, key: &str, file: &Path) -> Result<(), StorageError> {
        let content = tokio::fs::read(file)
            .await
            .map_err(|e| StorageError(format!("reading the dump: {e}")))?;
        let location = format!("s3://{}/{key}", self.0.bucket());
        self.0.write(&location, content).await
    }

    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        let location = format!("s3://{}/{key}", self.0.bucket());
        self.0.delete(&location).await
    }
}

/// Backups as files under one directory (LAKE_OLTP_BACKUP_DIR).
pub struct DirBackups {
    root: PathBuf,
}

impl DirBackups {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

#[async_trait::async_trait]
impl BackupStore for DirBackups {
    async fn put(&self, key: &str, file: &Path) -> Result<(), StorageError> {
        let fail = |e: std::io::Error| StorageError(format!("storing the backup: {e}"));
        let target = self.root.join(key);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(fail)?;
        }
        tokio::fs::copy(file, &target).await.map_err(fail)?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        match tokio::fs::remove_file(self.root.join(key)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(StorageError(format!("deleting the backup: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_directory_keeps_backups_under_their_key() {
        let root = std::env::temp_dir().join(format!("lake-backups-{}", uuid::Uuid::new_v4()));
        let dump = root.join("dump.sql");
        tokio::fs::create_dir_all(&root).await.unwrap();
        tokio::fs::write(&dump, b"-- dump\n").await.unwrap();
        let store = DirBackups::new(root.join("store"));
        store.put("oltp-backups/ws/db/b.sql", &dump).await.unwrap();
        let kept = tokio::fs::read(root.join("store/oltp-backups/ws/db/b.sql"))
            .await
            .unwrap();
        assert_eq!(kept, b"-- dump\n");
        store.delete("oltp-backups/ws/db/b.sql").await.unwrap();
        assert!(!root.join("store/oltp-backups/ws/db/b.sql").exists());
        store
            .delete("oltp-backups/ws/db/b.sql")
            .await
            .expect("a missing backup counts as deleted");
        tokio::fs::remove_dir_all(&root).await.unwrap();
    }
}
