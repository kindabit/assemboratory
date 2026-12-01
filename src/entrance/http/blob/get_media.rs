use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

use super::super::common::{HttpError, execute};
use crate::{
    System,
    system::blob::{GetMediaError, RequestedMediaRange},
};

/// 浏览器可直接用于 img/video/audio/a 的媒体 URL，支持单段 HTTP Byte Range。
pub async fn get_media(
    State(system): State<System>,
    Path(media_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, HttpError> {
    let requested_range = parse_browser_range(&headers)?;
    let is_partial = !matches!(requested_range, RequestedMediaRange::Full);
    execute(async move {
        let content = system
            .get_media(&media_id, requested_range)
            .await
            .map_err(|error| match error {
                GetMediaError::MediaNotFound { .. } => HttpError::not_found(error),
                GetMediaError::InvalidRange { .. } => HttpError::range_not_satisfiable(error),
                _ => HttpError::internal(error),
            })?;
        let status = if is_partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        };
        let content_length = content.blob.len();
        let mut response = (status, Bytes::from(content.blob)).into_response();
        let response_headers = response.headers_mut();
        response_headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&content.mime).map_err(HttpError::internal)?,
        );
        response_headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&content_length.to_string()).map_err(HttpError::internal)?,
        );
        response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        response_headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=31536000, immutable"),
        );
        if is_partial {
            response_headers.insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!(
                    "bytes {}-{}/{}",
                    content.range.start,
                    content.range.end.saturating_sub(1),
                    content.media_size
                ))
                .map_err(HttpError::internal)?,
            );
        }
        Ok(response)
    })
    .await
}

fn parse_browser_range(headers: &HeaderMap) -> Result<RequestedMediaRange, HttpError> {
    let Some(value) = headers.get(header::RANGE) else {
        return Ok(RequestedMediaRange::Full);
    };
    let value = value
        .to_str()
        .map_err(|_| HttpError::bad_request("Range header must be valid ASCII"))?;
    let spec = value
        .trim()
        .strip_prefix("bytes=")
        .ok_or_else(|| HttpError::bad_request("Range must use bytes"))?;
    if spec.contains(',') {
        return Err(HttpError::bad_request(
            "multiple media ranges are not supported",
        ));
    }
    let (start, end) = spec
        .split_once('-')
        .ok_or_else(|| HttpError::bad_request("invalid byte range"))?;
    if start.trim().is_empty() {
        let suffix = end
            .trim()
            .parse::<u64>()
            .map_err(|_| HttpError::bad_request("invalid suffix byte range"))?;
        return Ok(RequestedMediaRange::Suffix(suffix));
    }
    let start = start
        .trim()
        .parse::<u64>()
        .map_err(|_| HttpError::bad_request("invalid byte range start"))?;
    if end.trim().is_empty() {
        return Ok(RequestedMediaRange::From(start));
    }
    let end = {
        end.trim()
            .parse::<u64>()
            .map_err(|_| HttpError::bad_request("invalid byte range end"))?
            .checked_add(1)
            .ok_or_else(|| HttpError::range_not_satisfiable("byte range end overflow"))?
    };
    if end <= start {
        return Err(HttpError::range_not_satisfiable(
            "byte range end must not precede its start",
        ));
    }
    Ok(RequestedMediaRange::Range((start..end).into()))
}
