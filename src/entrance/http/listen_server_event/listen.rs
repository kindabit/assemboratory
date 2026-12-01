use axum::{extract::State, response::Response};

use super::super::{HttpState, common::sse_response};

#[axum::debug_handler]
pub async fn listen_server_event(
    State(HttpState { system, shutdown }): State<HttpState>,
) -> Response {
    sse_response(system.listen_server_event().await, shutdown)
}
