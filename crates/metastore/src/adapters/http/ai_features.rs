//! The AI gateway's channel, phase 17 (P17c): `POST feature-session
//! {endpoint, served_entity}` - not an openapi operation, like the rest of
//! `/internal/ai/v1` (`ai_gateway.rs`): the gateway's service token plus
//! the caller's data token, acting for the token's principal. The answer is
//! a served feature spec's lookups and on-demand functions (names, Postgres
//! locations, SQL bodies: M1), after CAN_QUERY for the caller and the
//! endpoint creator's EXECUTE and SELECT.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;

use super::AppState;
use super::error::UcError;
use super::gateway::caller;
use crate::application::ai::feature_session::FeatureSession;

#[derive(Deserialize)]
pub struct FeatureSessionRequest {
    pub endpoint: String,
    pub served_entity: String,
}

pub(super) async fn feature_session(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<FeatureSessionRequest>,
) -> Result<Json<FeatureSession>, UcError> {
    let c = caller(&s, &headers).await?;
    let session = s
        .services
        .ai
        .feature_session(c, &b.endpoint, &b.served_entity)
        .await?;
    Ok(Json(session))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use super::super::uc::objects::object_json;
    use lake_catalog::domain::feature_spec::FeatureLookup;
    use lake_catalog::domain::securable::Audit;
    use lake_catalog::domain::{ObjectSpec, Parent, UcObject};

    // covers("AC-AI17-42")
    #[test]
    fn a_feature_spec_is_a_function_with_no_sql_body() {
        let id = Uuid::nil();
        let o = UcObject {
            id,
            parent: Parent {
                metastore_id: id,
                catalog_id: Some(id),
                schema_id: Some(id),
                catalog_name: Some("c".into()),
                schema_name: Some("s".into()),
            },
            name: "spec".into(),
            comment: None,
            owner_subject: "user:ann".into(),
            spec: ObjectSpec::FeatureSpec {
                lookups: vec![FeatureLookup {
                    table: "c.s.t".into(),
                    table_id: id,
                    lookup_key: vec!["k".into()],
                    features: vec!["f".into()],
                    rename: Default::default(),
                }],
                functions: vec![],
            },
            audit: Audit::new("ann", Utc::now()),
        };
        let v = object_json(&o);
        assert_eq!(v["full_name"], "c.s.spec");
        assert_eq!(v["routine_body"], "EXTERNAL");
        assert_eq!(v["data_type"], "FEATURE_SPEC");
        // MCP function scopes and SQL only run functions with a SQL body.
        assert!(v.get("routine_definition").is_none());
        assert_eq!(v["feature_spec"]["lookups"][0]["table"], "c.s.t");
    }
}
