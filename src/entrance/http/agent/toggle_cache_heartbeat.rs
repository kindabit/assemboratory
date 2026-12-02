use axum::{Extension, Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, service::persistence::derived::AgentSanitized};

#[derive(Deserialize)]
pub struct ToggleCacheHeartbeatRequest {
    agent_id: String,
    max_cache_heartbeat_time: Option<i64>,
}

#[axum::debug_handler]
pub async fn toggle_cache_heartbeat(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ToggleCacheHeartbeatRequest>,
) -> Result<Json<AgentSanitized>, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "toggle_cache_heartbeat",
        move |system| async move {
            system
                .toggle_cache_heartbeat(&request.agent_id, request.max_cache_heartbeat_time)
                .await
                .map(Json)
                .map_err(HttpError::internal)
        },
    )
    .await
}
