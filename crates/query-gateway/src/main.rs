//! lake-query-gateway: composition root. Reads config, builds the OpenFGA,
//! metastore and ClickHouse adapters, wires QueryService and serves HTTP.

use lake_query_gateway::adapters::clickhouse::ClickHouse;
use lake_query_gateway::adapters::http::router;
use lake_query_gateway::adapters::metastore::Metastore;
use lake_query_gateway::adapters::openfga::OpenFga;
use lake_query_gateway::application::query::QueryService;
use lake_query_gateway::config::GatewayConfig;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let config = GatewayConfig::from_env(&|k| std::env::var(k).ok())?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let authorizer = OpenFga::new(http.clone(), &config.openfga_url, &config.openfga_store);
    let policies = Metastore::new(http.clone(), &config.metastore_url);
    let engine = ClickHouse::new(
        http,
        &config.clickhouse_url,
        config.serving_secret_dir.clone(),
    );
    let service = QueryService::new(
        config.data_token_key.clone(),
        Arc::new(authorizer),
        Arc::new(policies),
        Arc::new(engine),
    );
    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    tracing::info!(listen = %config.listen, cors = config.cors.is_enabled(), "lake-query-gateway serving");
    let cors = Arc::new(config.cors.clone());
    axum::serve(listener, router(Arc::new(service), cors)).await?;
    Ok(())
}
