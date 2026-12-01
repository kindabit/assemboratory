use axum::{extract::State, response::Response};

use super::super::common::{HttpError, execute, sse_response};
use crate::System;

#[axum::debug_handler]
pub async fn listen_server_event(State(system): State<System>) -> Result<Response, HttpError> {
    execute(async move {
        system
            .listen_server_event()
            .await
            .map(sse_response)
            .map_err(HttpError::internal)
    })
    .await
}
