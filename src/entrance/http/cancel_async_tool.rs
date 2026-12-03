use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, system::command_agent::CancelAsyncToolExecutionError};

#[derive(Deserialize)]
pub struct CancelAsyncToolRequest {
    agent_id: String,
    async_tool_execution_id: String,
}

#[axum::debug_handler]
pub async fn cancel_async_tool(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CancelAsyncToolRequest>,
) -> Result<StatusCode, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "cancel_async_tool",
        move |system| async move {
            system
                .cancel_async_tool_execution(&request.agent_id, &request.async_tool_execution_id)
                .await
                .map(|()| StatusCode::NO_CONTENT)
                .map_err(|error| match error {
                    CancelAsyncToolExecutionError::AsyncToolNotRunning { .. } => {
                        HttpError::not_found(error)
                    }
                    CancelAsyncToolExecutionError::GetAsyncToolExecutions(_)
                    | CancelAsyncToolExecutionError::KillAsyncToolExecution(_) => {
                        HttpError::internal(error)
                    }
                })
        },
    )
    .await
}
