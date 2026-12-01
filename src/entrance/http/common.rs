use std::{convert::Infallible, fmt::Display, future::Future, time::Duration};

use axum::{
    Json,
    extract::Request,
    http::{HeaderName, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::{Stream, StreamExt, stream};
use serde::Serialize;
use serde_json::json;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;

use crate::{System, system::accepted_request::RegisterRequestError};

#[derive(Clone)]
pub struct RequestId(pub String);

/// 统一解析请求 ID；只读接口可以不提供，写接口会在注册请求时检查必填性。
pub async fn request_id_middleware(
    mut request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let request_id = match request.headers().get("x-request-id") {
        Some(value) => value
            .to_str()
            .map_err(|_| HttpError::bad_request("X-Request-Id header must be valid ASCII"))?
            .to_owned(),
        None => String::new(),
    };
    request.extensions_mut().insert(RequestId(request_id));
    Ok(next.run(request).await)
}

#[derive(Debug)]
pub struct HttpError {
    status: StatusCode,
    message: String,
}

impl HttpError {
    pub fn bad_request(error: impl Display) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: error.to_string(),
        }
    }

    pub fn internal(error: impl Display) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    }

    pub fn not_found(error: impl Display) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: error.to_string(),
        }
    }

    pub fn range_not_satisfiable(error: impl Display) -> Self {
        Self {
            status: StatusCode::RANGE_NOT_SATISFIABLE,
            message: error.to_string(),
        }
    }

    fn from_register_request(error: RegisterRequestError) -> Self {
        let status = match error {
            RegisterRequestError::DuplicatedRequest => StatusCode::CONFLICT,
            RegisterRequestError::ShuttingDown(_) => StatusCode::SERVICE_UNAVAILABLE,
            RegisterRequestError::FailToAccessDatabase(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: error.to_string(),
        }
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.message,
            })),
        )
            .into_response()
    }
}

/// 在独立任务中执行入口逻辑，避免客户端断连取消已经开始的 System 调用。
pub async fn execute<T>(
    future: impl Future<Output = Result<T, HttpError>> + Send + 'static,
) -> Result<T, HttpError>
where
    T: Send + 'static,
{
    tokio::spawn(future)
        .await
        .map_err(|error| HttpError::internal(format_args!("HTTP operation task failed: {error}")))?
}

/// 先持久化请求 ID，再执行有副作用的 System 调用。
pub async fn execute_mutation<T, F, Fut>(
    system: System,
    request_id: String,
    operation: &'static str,
    call: F,
) -> Result<T, HttpError>
where
    T: Send + 'static,
    F: FnOnce(System) -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, HttpError>> + Send + 'static,
{
    if request_id.is_empty() {
        return Err(HttpError::bad_request("missing X-Request-Id header"));
    }
    execute(async move {
        system
            .register_request(&request_id, operation)
            .await
            .map_err(HttpError::from_register_request)?;
        call(system).await
    })
    .await
}

pub fn sse_response<T>(receiver: broadcast::Receiver<T>, shutdown: CancellationToken) -> Response
where
    T: Clone + Serialize + Send + 'static,
{
    // Firefox 可能在收到首个响应体分块后才完成 fetch()。立即写纯注释帧，
    // 让前端无需等待 15 秒 keep-alive 即可继续获取列表/快照；注释不是业务事件。
    let events =
        stream::once(async { Ok::<Event, Infallible>(Event::default().comment("subscribed")) })
            .chain(broadcast_event_stream(receiver, shutdown));
    let mut response = Sse::new(events)
        .keep_alive(
            KeepAlive::default()
                .interval(Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}

fn broadcast_event_stream<T>(
    receiver: broadcast::Receiver<T>,
    shutdown: CancellationToken,
) -> impl Stream<Item = Result<Event, Infallible>> + Send
where
    T: Clone + Serialize + Send + 'static,
{
    stream::unfold(
        (receiver, shutdown),
        |(mut receiver, shutdown)| async move {
            let received = tokio::select! {
                biased;
                _ = shutdown.cancelled() => return None,
                received = receiver.recv() => received,
            };
            match received {
                Ok(event) => {
                    let event = match Event::default().json_data(event) {
                        Ok(event) => event,
                        Err(error) => error_event(format!("failed to serialize event: {error}")),
                    };
                    Some((Ok(event), (receiver, shutdown)))
                }
                Err(RecvError::Lagged(skipped)) => Some((
                    Ok(error_event(format!(
                        "event receiver lagged; skipped {skipped} events"
                    ))),
                    (receiver, shutdown),
                )),
                Err(RecvError::Closed) => None,
            }
        },
    )
}

fn error_event(message: String) -> Event {
    Event::default()
        .event("error")
        .data(json!({ "error": message }).to_string())
}
