use axum::{Json, extract::State, response::Response};
use serde::Deserialize;

use super::super::common::{HttpError, execute, sse_response};
use crate::System;

#[derive(Deserialize)]
pub struct ListenAgentEventRequest {
    agent_id: String,
}

#[axum::debug_handler]
pub async fn listen_agent_event(
    State(system): State<System>,
    Json(request): Json<ListenAgentEventRequest>,
) -> Result<Response, HttpError> {
    execute(async move {
        system
            .listen_agent_event(&request.agent_id)
            .await
            .map(sse_response)
            .map_err(HttpError::internal)
    })
    .await
}
