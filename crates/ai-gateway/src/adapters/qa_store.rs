//! Conversations of Q&A spaces in the data plane (phase 16): one JSON
//! document per conversation, `<dir>/<workspace>/<space>/<id>.json`,
//! written whole through a temporary file and a rename. They hold
//! questions, SQL and feedback (M2), never rows, and never leave the data
//! plane. A Postgres-backed store can replace this one behind the port.

use std::path::{Path, PathBuf};

use tokio::sync::Mutex;
use uuid::Uuid;

use crate::domain::AiError;
use crate::domain::qa::Conversation;
use crate::ports::qa::ConversationStore;

pub struct ConversationFiles {
    dir: PathBuf,
    /// Serializes writes of this process (one gateway per data plane).
    write: Mutex<()>,
}

fn failed(what: &str, e: impl std::fmt::Display) -> AiError {
    AiError::Unavailable(format!("conversation store: {what}: {e}"))
}

impl ConversationFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            write: Mutex::new(()),
        }
    }

    fn space_dir(&self, workspace: Uuid, space: Uuid) -> PathBuf {
        self.dir.join(workspace.to_string()).join(space.to_string())
    }

    async fn read(path: &Path) -> Result<Option<Conversation>, AiError> {
        match tokio::fs::read(path).await {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| failed("a stored conversation is unreadable", e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed("read", e)),
        }
    }
}

#[async_trait::async_trait]
impl ConversationStore for ConversationFiles {
    async fn get(
        &self,
        workspace: Uuid,
        space: Uuid,
        id: Uuid,
    ) -> Result<Option<Conversation>, AiError> {
        let path = self.space_dir(workspace, space).join(format!("{id}.json"));
        Self::read(&path).await
    }

    async fn put(&self, c: &Conversation) -> Result<(), AiError> {
        let dir = self.space_dir(c.workspace_id, c.space_id);
        let bytes = serde_json::to_vec(c).map_err(|e| failed("encode", e))?;
        let _guard = self.write.lock().await;
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| failed("create", e))?;
        let tmp = dir.join(format!(".{}.{}.tmp", c.id, Uuid::new_v4().simple()));
        tokio::fs::write(&tmp, bytes)
            .await
            .map_err(|e| failed("write", e))?;
        tokio::fs::rename(&tmp, dir.join(format!("{}.json", c.id)))
            .await
            .map_err(|e| failed("rename", e))
    }

    async fn list(&self, workspace: Uuid, space: Uuid) -> Result<Vec<Conversation>, AiError> {
        let dir = self.space_dir(workspace, space);
        let mut entries = match tokio::fs::read_dir(&dir).await {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(failed("list", e)),
        };
        let mut out = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(|e| failed("list", e))? {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            match Self::read(&path).await {
                Ok(Some(c)) => out.push(c),
                Ok(None) => {}
                Err(e) => tracing::warn!("skipping a conversation: {e}"),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::qa::UNTITLED;

    #[tokio::test]
    async fn conversations_round_trip_per_space() {
        let dir = std::env::temp_dir().join(format!("qa-store-{}", Uuid::new_v4()));
        let store = ConversationFiles::new(dir.clone());
        let (ws, space) = (Uuid::new_v4(), Uuid::new_v4());
        let c = Conversation {
            id: Uuid::new_v4(),
            workspace_id: ws,
            space_id: space,
            owner: Uuid::new_v4(),
            asker: "ann".into(),
            title: UNTITLED.into(),
            created_at: 1,
            updated_at: 1,
            messages: vec![],
        };
        store.put(&c).await.unwrap();
        store.put(&c).await.unwrap();
        assert_eq!(store.get(ws, space, c.id).await.unwrap(), Some(c.clone()));
        assert_eq!(store.list(ws, space).await.unwrap().len(), 1);
        assert!(store.list(ws, Uuid::new_v4()).await.unwrap().is_empty());
        assert!(
            store
                .get(Uuid::new_v4(), space, c.id)
                .await
                .unwrap()
                .is_none()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
