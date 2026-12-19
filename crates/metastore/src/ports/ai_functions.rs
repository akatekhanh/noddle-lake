//! A workspace's AI function defaults (migration 0038), read and replaced
//! in the unit of work's workspace.

use async_trait::async_trait;
use lake_kernel::application::AppResult;

use crate::domain::ai_functions::AiFunctionSettings;

#[async_trait]
pub trait AiFunctionRepository: Send {
    /// The calling workspace's row, None when it never set defaults.
    async fn ai_function_settings(&mut self) -> AppResult<Option<AiFunctionSettings>>;
    /// Replace the calling workspace's row.
    async fn put_ai_function_settings(&mut self, s: &AiFunctionSettings) -> AppResult<()>;
}
