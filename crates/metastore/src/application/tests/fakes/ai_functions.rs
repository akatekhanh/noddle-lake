//! In-memory AiFunctionRepository (migration 0038), scoped to the unit of
//! work's workspace.

use async_trait::async_trait;

use super::MemUow;
use crate::domain::ai_functions::AiFunctionSettings;
use crate::ports::AiFunctionRepository;
use lake_kernel::application::AppResult;

#[async_trait]
impl AiFunctionRepository for MemUow {
    async fn ai_function_settings(&mut self) -> AppResult<Option<AiFunctionSettings>> {
        let ws = self.tenant.workspace_id;
        Ok(self
            .work
            .ai_functions
            .iter()
            .find(|(w, _)| *w == ws)
            .map(|(_, s)| s.clone()))
    }

    async fn put_ai_function_settings(&mut self, s: &AiFunctionSettings) -> AppResult<()> {
        let ws = self.tenant.workspace_id;
        let rows = &mut self.work.ai_functions;
        rows.retain(|(w, _)| *w != ws);
        rows.push((ws, s.clone()));
        Ok(())
    }
}
