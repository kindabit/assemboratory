use axum::{Extension, Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{
    System, service::persistence::derived::AgentSanitized, system::agent::CreateAgentError,
};

#[derive(Deserialize)]
pub struct CreateAgentRequest {
    agent_name: String,
    agent_preset_name: String,
    cwd: String,
}

#[axum::debug_handler]
pub async fn create_agent(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateAgentRequest>,
) -> Result<Json<AgentSanitized>, HttpError> {
    execute_mutation(system, request_id.0, "create_agent", |system| async move {
        system
            .create_agent(
                &request.agent_name,
                &request.agent_preset_name,
                &request.cwd,
            )
            .await
            .map(Json)
            .map_err(|error| match error {
                CreateAgentError::EmptyWorkingDirectory
                | CreateAgentError::WorkingDirectoryContainsControlCharacters { .. }
                | CreateAgentError::WorkingDirectoryNotAbsolute { .. }
                | CreateAgentError::FailToInspectWorkingDirectory { .. }
                | CreateAgentError::WorkingDirectoryNotDirectory { .. } => {
                    HttpError::bad_request(error)
                }
                _ => HttpError::internal(error),
            })
    })
    .await
}
