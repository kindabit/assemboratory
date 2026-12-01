use axum::{Json, extract::State};
use serde::Deserialize;

use super::super::common::{HttpError, execute};
use crate::{System, service::agent_event_hub::MessageVO};

#[derive(Deserialize)]
pub struct GetAgentHistoryRequest {
    agent_id: String,
    message_id: i64,
}

#[axum::debug_handler]
pub async fn get_agent_history(
    State(system): State<System>,
    Json(request): Json<GetAgentHistoryRequest>,
) -> Result<Json<Vec<MessageVO>>, HttpError> {
    execute(async move {
        system
            .get_agent_history(&request.agent_id, request.message_id)
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
