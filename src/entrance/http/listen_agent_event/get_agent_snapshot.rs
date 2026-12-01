use axum::{Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, execute};
use crate::{System, system::listen_agent_event::AgentSnapshot};

#[derive(Deserialize)]
pub struct GetAgentSnapshotRequest {
    agent_id: String,
}

#[axum::debug_handler]
pub async fn get_agent_snapshot(
    State(system): State<System>,
    Json(request): Json<GetAgentSnapshotRequest>,
) -> Result<Json<AgentSnapshot>, HttpError> {
    execute(async move {
        system
            .get_agent_snapshot(&request.agent_id)
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
