use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, service::agent_command_hub::AgentCommand};

#[derive(Deserialize)]
pub struct CommandAgentRequest {
    agent_id: String,
    agent_command: AgentCommand,
}

#[axum::debug_handler]
pub async fn command_agent(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CommandAgentRequest>,
) -> Result<StatusCode, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "command_agent",
        move |system| async move {
            system
                .command_agent(&request.agent_id, request.agent_command)
                .await
                .map(|()| StatusCode::NO_CONTENT)
                .map_err(HttpError::internal)
        },
    )
    .await
}
