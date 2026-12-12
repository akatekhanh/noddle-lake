//! stream_ingest jobs (business-spec streaming, ADR-031): a user kind that
//! appends Kafka-protocol topics to one bronze table. The control plane
//! never dials a broker: it checks the request and hands the agent the
//! connection's non-secret options; the agent reads the SASL password from
//! its data plane's secret store.
//!
//! - submit: the payload is parsed and normalized, the connection must be a
//!   KAFKA connection, and the caller needs USE CONNECTION on it;
//! - claim: the spec is rebuilt from the connection as it is now, and the
//!   run-as principal must still hold USE CONNECTION (a revoked grant or a
//!   deleted connection fails the job for good). The table write is checked
//!   as the run-as principal by the catalog when the worker commits.

use std::collections::BTreeMap;

use serde_json::Value;
use uuid::Uuid;

use super::Core;
use super::oltp::claims::{InternalSpec, Rebuilt};
use crate::domain::Job;
use crate::domain::stream::StreamIngest;
use crate::ports::UnitOfWork;
use lake_catalog::application::access;
use lake_catalog::application::objects::resolve_object;
use lake_catalog::domain::objects::ConnectionType;
use lake_catalog::domain::{ObjectSpec, SecurableKind};
use lake_kernel::application::authz::{Guard, Question};
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AuthzKind, RelationTuple, Tenant};
use lake_kernel::ports::Consistency;

/// The privilege a stream_ingest job needs on its connection.
const USE_CONNECTION: &str = "USE CONNECTION";

/// The agent's work for one run (agent.proto StreamIngestSpec). Holds no
/// secret: the password stays in the data plane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamIngestSpec {
    pub connection: String,
    /// Names the connection's namespace in the data plane's secret store.
    pub connection_id: Uuid,
    /// The connection's non-secret options.
    pub options: BTreeMap<String, String>,
    pub topics: Vec<String>,
    pub target_table: String,
    pub format: String,
    pub starting_offsets: String,
    pub max_records: u64,
}

/// A KAFKA connection: its id and options.
struct KafkaConnection {
    id: Uuid,
    options: BTreeMap<String, String>,
}

/// The KAFKA connection called `name`: NOT_FOUND when missing,
/// INVALID_PARAMETER_VALUE when it is another type.
async fn kafka_connection(uow: &mut dyn UnitOfWork, name: &str) -> AppResult<KafkaConnection> {
    let (o, _) = resolve_object(uow, SecurableKind::Connection, name).await?;
    match o.spec {
        ObjectSpec::Connection {
            connection_type: ConnectionType::Kafka,
            options,
        } => Ok(KafkaConnection { id: o.id, options }),
        _ => Err(AppError::invalid(format!(
            "INVALID_PARAMETER_VALUE: connection {name} is not a KAFKA connection"
        ))),
    }
}

fn use_relation() -> AppResult<String> {
    access::relation_of(Some(AuthzKind::Connection), USE_CONNECTION)
        .ok_or_else(|| AppError::internal("no relation for USE CONNECTION"))
}

fn denied(who: &str, connection: &str) -> String {
    format!("PERMISSION_DENIED: {who} does not have USE CONNECTION on connection {connection}.")
}

/// submitJob for kind stream_ingest: the normalized payload, once the
/// connection is a KAFKA connection the caller may use.
pub(super) async fn checked_payload(
    g: &Guard<'_>,
    uow: &mut dyn UnitOfWork,
    payload: &Value,
) -> AppResult<Value> {
    let request = StreamIngest::parse(payload)?;
    let connection = kafka_connection(uow, &request.connection).await?;
    let caller = g.principal().name.clone();
    let question = Question::new(use_relation()?, AuthzKind::Connection, connection.id);
    let held = g.explain(&caller, &[question]).await?;
    if held.first() != Some(&true) {
        return Err(AppError::PermissionDenied(denied(
            &caller,
            &request.connection,
        )));
    }
    Ok(request.to_payload())
}

/// The claim-time spec of a stream_ingest job, or why it can never run.
pub(super) async fn rebuild(core: &Core, job: &Job, account: Uuid) -> AppResult<Rebuilt> {
    let request = match StreamIngest::parse(&job.payload) {
        Ok(r) => r,
        Err(e) => return Ok(Rebuilt::Refused(e.to_string())),
    };
    let tenant = Tenant {
        account_id: account,
        workspace_id: job.workspace_id,
    };
    let mut uow = core.begin(tenant).await?;
    let connection = match kafka_connection(uow.as_mut(), &request.connection).await {
        Ok(c) => c,
        Err(AppError::NotFound(..)) => {
            return Ok(Rebuilt::Refused(format!(
                "connection {} no longer exists",
                request.connection
            )));
        }
        Err(AppError::InvalidParameter(why)) => return Ok(Rebuilt::Refused(why)),
        Err(e) => return Err(e),
    };
    drop(uow);
    let tuple = RelationTuple::new(
        user(&job.run_as),
        use_relation()?,
        object(AuthzKind::Connection, connection.id),
    );
    let context = [RelationTuple::caller(&job.run_as, job.workspace_id)];
    let held = core
        .deps
        .authorizer
        .check(account, &tuple, &context, Consistency::HigherConsistency)
        .await?;
    if !held {
        return Ok(Rebuilt::Refused(denied(&job.run_as, &request.connection)));
    }
    let catalog = request.catalog().to_string();
    Ok(Rebuilt::Granted(Box::new(InternalSpec {
        catalog,
        stream_ingest: Some(StreamIngestSpec {
            connection: request.connection,
            connection_id: connection.id,
            options: connection.options,
            topics: request.topics,
            target_table: request.target_table,
            format: request.format,
            starting_offsets: request.starting_offsets,
            max_records: request.max_records,
        }),
        ..InternalSpec::default()
    })))
}
