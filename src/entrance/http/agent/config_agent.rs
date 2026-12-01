use axum::{Extension, Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{
    System, service::persistence::derived::AgentSanitized, system::agent::ConfigAgentParameter,
};

#[derive(Deserialize)]
pub struct ConfigAgentRequest {
    agent_id: String,
    parameter: ConfigAgentParameter,
}

#[axum::debug_handler]
pub async fn config_agent(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ConfigAgentRequest>,
) -> Result<Json<AgentSanitized>, HttpError> {
    execute_mutation(system, request_id.0, "config_agent", |system| async move {
        system
            .config_agent(&request.agent_id, request.parameter)
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
