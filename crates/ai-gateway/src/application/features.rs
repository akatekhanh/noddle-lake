//! Feature serving endpoints (business-spec ai.feature_serving, phase 17
//! P17c). A served entity of entity_type feature_spec is answered here,
//! inside the invoke service's attempt loop - the call is already admitted
//! (token, CAN_QUERY, rate limits, input guardrails) and ends with the same
//! bookkeeping (output guardrails, usage without tokens, payload log,
//! inference and traces tables). The control plane's feature-session
//! checks the endpoint creator's rights and names the online tables and
//! function bodies; the records, keys and feature values never leave the
//! data plane.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::invoke::{Admitted, InvokeService, Invoked};
use crate::domain::AiError;
use crate::domain::config::ServedEntity;
use crate::domain::features::{
    FeatureSession, Record, apply_lookup, function_args, lookup_keys, records,
};
use crate::ports::ProviderReply;
use crate::ports::features::{FeatureBackends, OnDemand, OnlineRead, OnlineStore};

const NOT_SERVED: &str = "FAILED_PRECONDITION: this data plane serves no feature specs: it has no operational Postgres configured.";

/// The usage status of a refused feature call (its HTTP status).
fn refused_status(e: &AiError) -> &'static str {
    match e {
        AiError::PermissionDenied(_) => "provider_403",
        AiError::NotFound(_) => "provider_404",
        AiError::Unavailable(_) => "provider_unavailable",
        _ => "provider_400",
    }
}

/// The feature vectors of `records`, one output object per record, in
/// order: each lookup reads its online table, then each on-demand function
/// is evaluated over request fields and earlier outputs.
pub async fn feature_vectors(
    session: &FeatureSession,
    records: &[Record],
    store: &dyn OnlineStore,
    on_demand: &dyn OnDemand,
) -> Result<Vec<Record>, AiError> {
    let mut outputs = vec![Record::new(); records.len()];
    for l in &session.lookups {
        let (keys, per_record) = lookup_keys(records, l)?;
        let read = OnlineRead {
            database: &l.database,
            table: &l.pg_table,
            key_columns: &l.primary_keys,
            columns: &l.features,
            keys: &keys,
        };
        let found: HashMap<Vec<String>, Record> = store.lookup(read).await?.into_iter().collect();
        apply_lookup(&mut outputs, l, &per_record, &found);
    }
    for f in &session.functions {
        let args = function_args(records, &outputs, f)?;
        let values = on_demand.evaluate(f, args).await?;
        if values.len() != outputs.len() {
            return Err(AiError::Unavailable(format!(
                "on-demand function {} answered {} values for {} records",
                f.function,
                values.len(),
                outputs.len()
            )));
        }
        for (out, v) in outputs.iter_mut().zip(values) {
            out.insert(f.output_name.clone(), v);
        }
    }
    Ok(outputs)
}

impl InvokeService {
    /// Answer an admitted call whose picked entity serves a feature spec.
    pub(super) async fn serve_features(
        &self,
        mut a: Admitted,
        entity: &ServedEntity,
        body: Value,
    ) -> Result<Invoked, AiError> {
        let request = a.finish.call.captures().then(|| body.clone());
        a.finish.call.served_entity = Some(entity.name.clone());
        a.finish.call.operation = "feature_lookup";
        match self.vectors(&a, entity, &body).await {
            Ok(outputs) => {
                let outputs: Vec<Value> = outputs.into_iter().map(Value::Object).collect();
                let reply = ProviderReply {
                    status: 200,
                    body: json!({ "outputs": outputs }),
                };
                self.whole(a, reply, "", request).await
            }
            Err(e) => {
                a.finish
                    .refused(refused_status(&e), request.unwrap_or_default());
                Err(e)
            }
        }
    }

    async fn vectors(
        &self,
        a: &Admitted,
        entity: &ServedEntity,
        body: &Value,
    ) -> Result<Vec<Record>, AiError> {
        let backends: &FeatureBackends = self
            .features
            .get()
            .ok_or_else(|| AiError::FailedPrecondition(NOT_SERVED.into()))?;
        let records = records(body)?;
        let session = backends
            .control
            .feature_session(&a.finish.token, &a.session.name, &entity.name)
            .await?;
        feature_vectors(
            &session,
            &records,
            backends.store.as_ref(),
            backends.on_demand.as_ref(),
        )
        .await
    }
}
