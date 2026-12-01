use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::super::common::{HttpError, execute};
use crate::System;

#[derive(Deserialize)]
pub struct GetPreviewRequest {
    media_id: String,
}

#[axum::debug_handler]
pub async fn get_preview(
    State(system): State<System>,
    Json(request): Json<GetPreviewRequest>,
) -> Result<Response, HttpError> {
    execute(async move {
        system
            .get_preview(&request.media_id)
            .await
            .map(|preview| match preview {
                Some(preview) => (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "image/webp")],
                    Bytes::from(preview),
                )
                    .into_response(),
                None => StatusCode::NO_CONTENT.into_response(),
            })
            .map_err(HttpError::internal)
    })
    .await
}
