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
pub struct GetMediaRequest {
    media_id: String,
    start: u64,
    end: u64,
}

#[axum::debug_handler]
pub async fn get_media(
    State(system): State<System>,
    Json(request): Json<GetMediaRequest>,
) -> Result<Response, HttpError> {
    execute(async move {
        system
            .get_media(&request.media_id, (request.start..request.end).into())
            .await
            .map(|media| {
                (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "application/octet-stream")],
                    Bytes::from(media),
                )
                    .into_response()
            })
            .map_err(HttpError::internal)
    })
    .await
}
