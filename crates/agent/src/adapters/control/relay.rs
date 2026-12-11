//! Hybrid metadata relay (contracts/agent.proto WriteMetadata / ReadMetadata):
//! the metastore holds no storage credential, so it asks this agent, over
//! the stream the agent opened, to write and read Iceberg table metadata
//! files with the agent's own identity. Only table metadata files in the
//! agent's bucket are touched, and only M1 content goes back.

use super::proto::agent_message::Body as Up;
use super::proto::control_message::Body as Down;
use super::proto::{
    AgentMessage, ControlMessage, MetadataRead, MetadataWritten, ReadMetadata, WriteMetadata,
};
use crate::domain::metadata::{is_m1_metadata, is_metadata_location};
use crate::ports::MetadataFiles;
use std::sync::Arc;
use tokio::sync::mpsc;

/// Hello capability that tells the control plane this agent serves the relay.
pub const RELAY_CAPABILITY: &str = "metadata_relay";

pub enum Request {
    Write(WriteMetadata),
    Read(ReadMetadata),
}

/// Where an inbound control message goes.
pub enum Routed {
    Relay(Request),
    /// Everything else, for the dispatcher.
    Control(Box<ControlMessage>),
}

pub fn route(message: ControlMessage) -> Routed {
    match message.body {
        Some(Down::WriteMetadata(w)) => Routed::Relay(Request::Write(w)),
        Some(Down::ReadMetadata(r)) => Routed::Relay(Request::Read(r)),
        body => Routed::Control(Box::new(ControlMessage { body })),
    }
}

/// Adds the relay capability to a Hello.
pub fn offer(hello: &mut AgentMessage) {
    if let Some(Up::Hello(h)) = hello.body.as_mut() {
        h.capabilities.push(RELAY_CAPABILITY.to_string());
    }
}

/// Answers `request` in the background; the reply goes out on `tx`.
pub fn spawn(
    files: Option<Arc<dyn MetadataFiles>>,
    request: Request,
    tx: mpsc::Sender<AgentMessage>,
) {
    tokio::spawn(async move {
        let reply = match request {
            Request::Write(w) => Up::MetadataWritten(write(files.as_deref(), w).await),
            Request::Read(r) => Up::MetadataRead(read(files.as_deref(), r).await),
        };
        // A closed stream loses the reply; the metastore times the request out.
        let _ = tx.send(AgentMessage { body: Some(reply) }).await;
    });
}

fn checked<'a>(
    files: Option<&'a dyn MetadataFiles>,
    location: &str,
) -> Result<&'a dyn MetadataFiles, String> {
    let Some(files) = files else {
        return Err("this agent holds no storage identity (not hybrid)".into());
    };
    if is_metadata_location(location, files.bucket()) {
        Ok(files)
    } else {
        Err("only table metadata files in the data plane's bucket are relayed".into())
    }
}

async fn write_file(
    files: Option<&dyn MetadataFiles>,
    location: &str,
    content: Vec<u8>,
) -> Result<(), String> {
    let files = checked(files, location)?;
    if !is_m1_metadata(&content) {
        return Err("relayed content is not Iceberg table metadata".into());
    }
    let bytes = content.len();
    files
        .write(location, content)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(location, bytes, "relayed metadata write");
    Ok(())
}

/// Never returns anything but M1: a file that is not table metadata JSON
/// without statistics stays in the data plane.
async fn read_file(files: Option<&dyn MetadataFiles>, location: &str) -> Result<Vec<u8>, String> {
    let files = checked(files, location)?;
    let content = files.read(location).await.map_err(|e| e.to_string())?;
    if !is_m1_metadata(&content) {
        return Err("the file is not Iceberg table metadata".into());
    }
    tracing::info!(location, bytes = content.len(), "relayed metadata read");
    Ok(content)
}

async fn write(files: Option<&dyn MetadataFiles>, w: WriteMetadata) -> MetadataWritten {
    let error = write_file(files, &w.location, w.content)
        .await
        .err()
        .unwrap_or_default();
    MetadataWritten {
        request_id: w.request_id,
        error,
    }
}

async fn read(files: Option<&dyn MetadataFiles>, r: ReadMetadata) -> MetadataRead {
    let (content, error) = match read_file(files, &r.location).await {
        Ok(content) => (content, String::new()),
        Err(e) => (Vec::new(), e),
    };
    MetadataRead {
        request_id: r.request_id,
        content,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::StorageError;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemFiles(Mutex<HashMap<String, Vec<u8>>>);

    #[async_trait::async_trait]
    impl MetadataFiles for MemFiles {
        fn bucket(&self) -> &str {
            "lake"
        }
        async fn write(&self, location: &str, content: Vec<u8>) -> Result<(), StorageError> {
            self.0.lock().unwrap().insert(location.into(), content);
            Ok(())
        }
        async fn read(&self, location: &str) -> Result<Vec<u8>, StorageError> {
            self.0
                .lock()
                .unwrap()
                .get(location)
                .cloned()
                .ok_or_else(|| StorageError("missing".into()))
        }
    }

    const META: &[u8] = br#"{"format-version":2,"table-uuid":"u","location":"s3://lake/t"}"#;
    const AT: &str = "s3://lake/t/metadata/00001-x.metadata.json";

    fn write_request(location: &str, content: &[u8]) -> WriteMetadata {
        WriteMetadata {
            request_id: "r1".into(),
            location: location.into(),
            content: content.to_vec(),
        }
    }

    #[tokio::test]
    async fn writes_and_reads_table_metadata_only() {
        let files = MemFiles::default();
        let done = write(Some(&files), write_request(AT, META)).await;
        assert_eq!(done.error, "");
        let back = read(
            Some(&files),
            ReadMetadata {
                request_id: "r2".into(),
                location: AT.into(),
            },
        )
        .await;
        assert_eq!((back.content.as_slice(), back.error.as_str()), (META, ""));

        let data = "s3://lake/t/data/x.parquet";
        assert_ne!(
            write(Some(&files), write_request(data, META)).await.error,
            ""
        );
        let other_bucket = "s3://other/t/metadata/1.metadata.json";
        let refused = write(Some(&files), write_request(other_bucket, META)).await;
        assert_ne!(refused.error, "");
        assert_ne!(
            write(Some(&files), write_request(AT, b"Obj\x01"))
                .await
                .error,
            ""
        );
        assert_ne!(write(None, write_request(AT, META)).await.error, "");
    }

    #[tokio::test]
    async fn never_returns_a_file_with_statistics() {
        let files = MemFiles::default();
        let stats =
            br#"{"format-version":2,"table-uuid":"u","location":"s3://lake/t","lower_bounds":{}}"#;
        files.0.lock().unwrap().insert(AT.into(), stats.to_vec());
        let back = read(
            Some(&files),
            ReadMetadata {
                request_id: "r".into(),
                location: AT.into(),
            },
        )
        .await;
        assert!(back.content.is_empty());
        assert_ne!(back.error, "");
    }
}
