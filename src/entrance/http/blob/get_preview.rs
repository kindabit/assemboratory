use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use super::super::common::{HttpError, execute};
use crate::{System, system::blob::GetPreviewError};

/// 可直接用于 `<img src>` 的 WebP 预览；没有预览时返回 204。
#[axum::debug_handler]
pub async fn get_preview(
    State(system): State<System>,
    Path(media_id): Path<String>,
) -> Result<Response, HttpError> {
    execute(async move {
        let preview = system
            .get_preview(&media_id)
            .await
            .map_err(|error| match error {
                GetPreviewError::MediaNotFound { .. } => HttpError::not_found(error),
                _ => HttpError::internal(error),
            })?;
        let Some(preview) = preview else {
            return Ok(StatusCode::NO_CONTENT.into_response());
        };

        let mut response = (StatusCode::OK, Bytes::from(preview)).into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=31536000, immutable"),
        );
        Ok(response)
    })
    .await
}
