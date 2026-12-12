//! OpenAI-compatible providers over HTTP: `POST {base_url}/{path}` with the
//! connection's key as the bearer. Errors never carry the URL (it may hold
//! a key in a query string) nor the key; the application redacts the key
//! from answers and streams as well.

use tokio::sync::mpsc;

use crate::domain::AiError;
use crate::ports::{Provider, ProviderCall, ProviderReply, ProviderStream};

pub struct HttpProvider {
    http: reqwest::Client,
}

impl HttpProvider {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    async fn send(&self, call: &ProviderCall) -> Result<reqwest::Response, AiError> {
        let url = format!("{}/{}", call.base_url.trim_end_matches('/'), call.path);
        self.http
            .post(url)
            .bearer_auth(&call.key)
            .json(&call.body)
            .send()
            .await
            .map_err(|e| AiError::Unavailable(format!("provider: {}", e.without_url())))
    }
}

#[async_trait::async_trait]
impl Provider for HttpProvider {
    async fn call(&self, call: ProviderCall) -> Result<ProviderReply, AiError> {
        let response = self.send(&call).await?;
        let status = response.status().as_u16();
        let text = response
            .text()
            .await
            .map_err(|e| AiError::Unavailable(format!("provider: {}", e.without_url())))?;
        let body = serde_json::from_str(&text)
            .unwrap_or_else(|_| serde_json::json!({ "error": { "message": text } }));
        Ok(ProviderReply { status, body })
    }

    async fn stream(&self, call: ProviderCall) -> Result<ProviderStream, AiError> {
        let mut response = self.send(&call).await?;
        let status = response.status().as_u16();
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(async move {
            loop {
                match response.chunk().await {
                    Ok(Some(bytes)) => {
                        if tx.send(Ok(bytes.to_vec())).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => return,
                    Err(e) => {
                        let _ = tx.send(Err(format!("provider: {}", e.without_url()))).await;
                        return;
                    }
                }
            }
        });
        Ok(ProviderStream { status, chunks: rx })
    }
}
