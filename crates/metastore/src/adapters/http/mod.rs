//! HTTP adapter (axum). Routes come from the route tables (`routes`,
//! `phase9`) whose entries match contracts/openapi.yaml#paths; tests/contract_guards.rs compares them
//! (P-AUTHZ-02). Handlers are thin: parse, call one service, map the result.
//! One audit layer wraps every route and the fallback (P-AUDIT-01).

mod ai_features;
mod ai_gateway;
mod ai_gateway_eval;
pub mod audit;
pub mod auth;
mod billing;
mod dashboards;
pub mod error;
mod evaluations;
pub mod gate;
mod gateway;
mod gateway_foreign;
mod gateway_metric_views;
mod iceberg;
mod lake;
mod metric_views;
mod phase11;
mod phase9;
mod platform;
mod qa_spaces;
mod quality;
mod routes;
mod scim;
mod search;
mod signin;
mod uc;

use std::sync::Arc;

use axum::Router;
use axum::routing::{MethodFilter, MethodRouter};

use crate::application::Services;
use crate::ports::TokenSigner;

#[derive(Clone)]
pub struct AppState {
    pub services: Arc<Services>,
    /// ADR-016 default: static development tokens (never deployable).
    pub dev_auth: bool,
    /// Verifies `job:<token>` bearer tokens.
    pub tokens: Arc<dyn TokenSigner>,
}

/// Builds the method router of one operation.
pub type Handler = fn(MethodFilter) -> MethodRouter<AppState>;

/// One registered operation: operationId, method, path relative to `/api`
/// (the openapi server URL), in openapi template syntax, and its handler.
#[derive(Clone, Copy)]
pub struct Route {
    pub operation: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub handler: Handler,
}

const fn route(
    operation: &'static str,
    method: &'static str,
    path: &'static str,
    handler: Handler,
) -> Route {
    Route {
        operation,
        method,
        path,
        handler,
    }
}

fn filter(method: &str) -> Option<MethodFilter> {
    match method {
        "get" => Some(MethodFilter::GET),
        "post" => Some(MethodFilter::POST),
        "put" => Some(MethodFilter::PUT),
        "patch" => Some(MethodFilter::PATCH),
        "delete" => Some(MethodFilter::DELETE),
        "head" => Some(MethodFilter::HEAD),
        _ => None,
    }
}

/// Every registered operation: the area tables and the phase-9 and
/// phase-11 tables.
pub fn all_routes() -> impl Iterator<Item = &'static Route> {
    routes::tables()
        .into_iter()
        .flatten()
        .chain(phase9::ROUTES9)
        .chain(phase11::ROUTES11)
        .chain(billing::ROUTES_BILLING)
        .chain(signin::ROUTES_SIGNIN)
        .chain(search::ROUTES_SEARCH)
        .chain(dashboards::ROUTES_DASHBOARDS)
        .chain(qa_spaces::ROUTES_QA_SPACES)
        .chain(quality::ROUTES_QUALITY)
        .chain(evaluations::ROUTES_EVALUATIONS)
        .chain(metric_views::ROUTES_METRIC_VIEWS)
}

/// The full router: every route under `/api`, nothing else registered; a
/// path no route serves answers 404. The audit layer wraps all of them.
pub fn router(state: AppState) -> anyhow::Result<Router> {
    let mut router = Router::new();
    for r in all_routes() {
        let method = filter(r.method).ok_or_else(|| {
            anyhow::anyhow!("route {}: unsupported method {}", r.operation, r.method)
        })?;
        router = router.route(&format!("/api{}", r.path), (r.handler)(method));
    }
    let router = router
        .fallback(audit::no_route)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            audit::audit,
        ))
        // The query gateway's channel: not an openapi operation, not audited
        // as one (it carries no caller request; see gateway.rs).
        .merge(gateway::routes())
        .merge(gateway_foreign::routes())
        .merge(gateway_metric_views::routes())
        // The AI gateway's channel (phase 10), likewise.
        .merge(ai_gateway::routes())
        .merge(ai_gateway_eval::routes());
    Ok(router.with_state(state))
}
