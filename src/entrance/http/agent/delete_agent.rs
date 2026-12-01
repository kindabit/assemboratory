use axum::{Extension, Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, service::persistence::derived::AgentSanitized};

#[derive(Deserialize)]
pub struct DeleteAgentRequest {
    agent_id: String,
}

#[axum::debug_handler]
pub async fn delete_agent(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DeleteAgentRequest>,
) -> Result<Json<AgentSanitized>, HttpError> {
    execute_mutation(system, request_id.0, "delete_agent", |system| async move {
        system
            .delete_agent(&request.agent_id)
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
