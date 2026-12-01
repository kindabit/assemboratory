use axum::{Json, extract::State};

use super::super::common::{HttpError, execute};
use crate::{System, service::persistence::derived::AgentPresetSanitized};

#[axum::debug_handler]
pub async fn list_agent_presets(
    State(system): State<System>,
) -> Result<Json<Vec<AgentPresetSanitized>>, HttpError> {
    execute(async move {
        system
            .list_agent_presets()
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
