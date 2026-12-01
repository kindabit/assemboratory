use axum::{Json, extract::State, response::Response};
use serde::Deserialize;

use super::super::{
    HttpState,
    common::{HttpError, execute, sse_response},
};

#[derive(Deserialize)]
pub struct ListenAgentEventRequest {
    agent_id: String,
}

#[axum::debug_handler]
pub async fn listen_agent_event(
    State(HttpState { system, shutdown }): State<HttpState>,
    Json(request): Json<ListenAgentEventRequest>,
) -> Result<Response, HttpError> {
    execute(async move {
        system
            .listen_agent_event(&request.agent_id)
            .await
            .map(|receiver| sse_response(receiver, shutdown))
            .map_err(HttpError::internal)
    })
    .await
}
