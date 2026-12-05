use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::common::{HttpError, RequestId, execute_mutation};
use crate::{
    System,
    service::tool_store::{InteractionResult, ResolveInteractionError},
};

#[derive(Deserialize)]
pub struct ResolveToolInteractionRequest {
    agent_id: String,
    interaction_id: i64,
    interaction_result: InteractionResult,
}

#[axum::debug_handler]
pub async fn resolve_tool_interaction(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ResolveToolInteractionRequest>,
) -> Result<StatusCode, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "resolve_tool_interaction",
        move |system| async move {
            system
                .resolve_tool_interaction(
                    &request.agent_id,
                    request.interaction_id,
                    request.interaction_result,
                )
                .await
                .map(|()| StatusCode::NO_CONTENT)
                .map_err(|error| match error {
                    ResolveInteractionError::InteractionNotFound { .. } => {
                        HttpError::not_found(error)
                    }
                    ResolveInteractionError::ResultVariantMismatch { .. } => {
                        HttpError::bad_request(error)
                    }
                })
        },
    )
    .await
}
