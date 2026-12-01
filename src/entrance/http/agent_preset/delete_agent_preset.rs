use axum::{Extension, Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, service::persistence::derived::AgentPresetSanitized};

#[derive(Deserialize)]
pub struct DeleteAgentPresetRequest {
    name: String,
}

#[axum::debug_handler]
pub async fn delete_agent_preset(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DeleteAgentPresetRequest>,
) -> Result<Json<AgentPresetSanitized>, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "delete_agent_preset",
        |system| async move {
            system
                .delete_agent_preset(&request.name)
                .await
                .map(Json)
                .map_err(HttpError::internal)
        },
    )
    .await
}
