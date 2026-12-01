use axum::{extract::State, response::Response};

use super::super::{
    HttpState,
    common::{HttpError, execute, sse_response},
};

#[axum::debug_handler]
pub async fn listen_server_event(
    State(HttpState { system, shutdown }): State<HttpState>,
) -> Result<Response, HttpError> {
    execute(async move {
        system
            .listen_server_event()
            .await
            .map(|receiver| sse_response(receiver, shutdown))
            .map_err(HttpError::internal)
    })
    .await
}
