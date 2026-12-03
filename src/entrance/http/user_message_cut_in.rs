use axum::{Extension, Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::common::{HttpError, RequestId, execute_mutation};
use crate::{System, system::message_agent::UserMessageCutInError};

#[derive(Deserialize)]
pub struct UserMessageCutInRequest {
    inbox_id: i64,
}

#[axum::debug_handler]
pub async fn user_message_cut_in(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<UserMessageCutInRequest>,
) -> Result<StatusCode, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "user_message_cut_in",
        move |system| async move {
            system
                .user_message_cut_in(request.inbox_id)
                .await
                .map(|()| StatusCode::NO_CONTENT)
                .map_err(|error| match error {
                    UserMessageCutInError::InboxNotFound { .. } => HttpError::not_found(error),
                    UserMessageCutInError::NotUserMessage { .. } => HttpError::bad_request(error),
                    UserMessageCutInError::FailToAccessDatabase(_) => HttpError::internal(error),
                })
        },
    )
    .await
}
