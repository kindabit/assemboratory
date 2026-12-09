use std::{collections::VecDeque, fmt, pin::Pin};

use futures_channel::mpsc;
use futures_util::{Stream, StreamExt};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_streams::ReadableStream;
use web_sys::{AbortController, FormData, Headers, Request, RequestInit, Response};

use crate::models::{
    Agent, AgentCommand, AgentPreset, AgentSnapshot, DirectoryListing, NetworkParameter, Provider,
};

const MAX_SSE_BUFFER_SIZE: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError(pub String);

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        Self(format!("JSON 数据无效：{error}"))
    }
}

fn normalize_js_error_text(text: String) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || matches!(trimmed, "{}" | "null" | "undefined") {
        None
    } else {
        Some(text)
    }
}

fn js_error(error: JsValue) -> ApiError {
    error
        .as_string()
        .and_then(normalize_js_error_text)
        .or_else(|| {
            js_sys::Reflect::get(&error, &JsValue::from_str("message"))
                .ok()?
                .as_string()
                .and_then(normalize_js_error_text)
        })
        .or_else(|| {
            js_sys::JSON::stringify(&error)
                .ok()?
                .as_string()
                .and_then(normalize_js_error_text)
        })
        .map(ApiError)
        .unwrap_or_else(|| ApiError("网络连接失败或服务端不可用".to_owned()))
}

fn window() -> Result<web_sys::Window, ApiError> {
    web_sys::window().ok_or_else(|| ApiError("当前环境没有 window".to_owned()))
}

/// Trunk 默认运行在 8080，并通过同源 `/api` 代理；生产构建直接与 API 同源。
pub fn api_url(path: &str) -> Result<String, ApiError> {
    let window = window()?;
    let location = window.location();
    if location.port().map_err(js_error)? == "8080" {
        Ok(format!("/api{path}"))
    } else {
        Ok(path.to_owned())
    }
}

fn request_id() -> String {
    if let Some(id) = window()
        .ok()
        .and_then(|window| window.crypto().ok())
        .map(|crypto| crypto.random_uuid())
    {
        return id;
    }
    format!(
        "web-{}-{}",
        js_sys::Date::now() as u64,
        (js_sys::Math::random() * 1_000_000_000.0) as u64
    )
}

enum Payload {
    Empty,
    Json(String),
    Multipart(FormData),
}

async fn request(path: &str, payload: Payload, mutation: bool) -> Result<Response, ApiError> {
    let url = api_url(path)?;
    let headers = Headers::new().map_err(js_error)?;
    if mutation {
        headers
            .set("X-Request-Id", &request_id())
            .map_err(js_error)?;
    }
    let options = RequestInit::new();
    options.set_method("POST");
    match &payload {
        Payload::Empty => {}
        Payload::Json(body) => {
            headers
                .set("Content-Type", "application/json")
                .map_err(js_error)?;
            options.set_body(&JsValue::from_str(body));
        }
        Payload::Multipart(form) => {
            // 不手工设置 Content-Type，让浏览器生成 multipart boundary。
            options.set_body(form.as_ref());
        }
    }
    options.set_headers(&headers);
    let request = Request::new_with_str_and_init(&url, &options).map_err(js_error)?;
    let response = JsFuture::from(window()?.fetch_with_request(&request))
        .await
        .map_err(js_error)?
        .dyn_into::<Response>()
        .map_err(js_error)?;

    if response.ok() {
        return Ok(response);
    }
    let status = response.status();
    let body = JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .unwrap_or_default();
    let message = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|body| body.get("error")?.as_str().map(str::to_owned))
        .filter(|message| !message.is_empty())
        .unwrap_or(body);
    Err(ApiError(format!(
        "HTTP {status}{}",
        if message.is_empty() {
            String::new()
        } else {
            format!("：{message}")
        }
    )))
}

async fn response_json<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    let body = JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .ok_or_else(|| ApiError("响应不是有效 UTF-8 文本".to_owned()))?;
    serde_json::from_str(&body).map_err(Into::into)
}

async fn post_empty<T: DeserializeOwned>(path: &str) -> Result<T, ApiError> {
    response_json(request(path, Payload::Empty, false).await?).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(path: &str, body: &B) -> Result<T, ApiError> {
    let body = serde_json::to_string(body)?;
    response_json(request(path, Payload::Json(body), false).await?).await
}

async fn post_mutation<B: Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
) -> Result<T, ApiError> {
    let body = serde_json::to_string(body)?;
    response_json(request(path, Payload::Json(body), true).await?).await
}

async fn post_mutation_unit<B: Serialize>(path: &str, body: &B) -> Result<(), ApiError> {
    let body = serde_json::to_string(body)?;
    request(path, Payload::Json(body), true).await.map(|_| ())
}

pub async fn list_providers() -> Result<Vec<Provider>, ApiError> {
    post_empty("/provider/list-available-provider").await
}

pub async fn list_presets() -> Result<Vec<AgentPreset>, ApiError> {
    post_empty("/agent-preset/list-agent-presets").await
}

pub async fn list_agents() -> Result<Vec<Agent>, ApiError> {
    post_empty("/agent/list-agents").await
}

pub async fn query_usage_statistics(
    parameter: &crate::models::UsageStatisticsQuery,
) -> Result<crate::models::UsageStatisticsPage, ApiError> {
    post_json("/usage-statistics/query-usage-statistics", parameter).await
}

pub async fn get_snapshot(agent_id: &str) -> Result<AgentSnapshot, ApiError> {
    post_json(
        "/agent/get-agent-snapshot",
        &serde_json::json!({ "agent_id": agent_id }),
    )
    .await
}

pub async fn get_history(
    agent_id: &str,
    before: i64,
) -> Result<Vec<crate::models::Message>, ApiError> {
    post_json(
        "/agent/get-agent-history",
        &serde_json::json!({ "agent_id": agent_id, "message_id": before }),
    )
    .await
}

pub async fn create_agent(name: &str, preset: &str, cwd: &str) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/create-agent",
        &serde_json::json!({
            "agent_name": name,
            "agent_preset_name": preset,
            "cwd": cwd,
        }),
    )
    .await
}

/// 只读目录浏览；`path` 为 `None` 时从虚拟根（Windows 盘符列表 / 其他平台 `/`）开始。
pub async fn list_directory(path: Option<&str>) -> Result<DirectoryListing, ApiError> {
    post_json(
        "/server/list-directory",
        &serde_json::json!({ "path": path }),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_preset(
    name: &str,
    description: &str,
    provider_id: &str,
    model_id: &str,
    format: crate::models::Format,
    preset: crate::models::Preset,
    key: Option<&str>,
    network_parameter: &NetworkParameter,
    network_error_retry: i64,
    server_error_retry: i64,
    malformed_output_retry: i64,
    cache_heartbeat_interval: i64,
    cache_heartbeat_minimal_context: i64,
) -> Result<AgentPreset, ApiError> {
    post_mutation(
        "/agent-preset/upsert-agent-preset",
        &serde_json::json!({
            "name": name,
            "description": description,
            "provider_id": provider_id,
            "model_id": model_id,
            "format": format,
            "preset": preset,
            "key": key,
            "network_parameter": network_parameter,
            "network_error_retry": network_error_retry,
            "server_error_retry": server_error_retry,
            "malformed_output_retry": malformed_output_retry,
            "cache_heartbeat_interval": cache_heartbeat_interval,
            "cache_heartbeat_minimal_context": cache_heartbeat_minimal_context,
        }),
    )
    .await
}

pub async fn delete_preset(name: &str) -> Result<AgentPreset, ApiError> {
    post_mutation(
        "/agent-preset/delete-agent-preset",
        &serde_json::json!({ "name": name }),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn config_agent(
    agent_id: &str,
    provider_id: &str,
    model_id: &str,
    format: crate::models::Format,
    preset: crate::models::Preset,
    key: Option<&str>,
    network_parameter: &NetworkParameter,
    network_error_retry: i64,
    server_error_retry: i64,
    malformed_output_retry: i64,
    cache_heartbeat_interval: i64,
    cache_heartbeat_minimal_context: i64,
    auto_mode: bool,
) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/config-agent",
        &serde_json::json!({
            "agent_id": agent_id,
            "parameter": {
                "provider_id": provider_id,
                "model_id": model_id,
                "format": format,
                "preset": preset,
                "key": key,
                "network_parameter": network_parameter,
                "network_error_retry": network_error_retry,
                "server_error_retry": server_error_retry,
                "malformed_output_retry": malformed_output_retry,
                "cache_heartbeat_interval": cache_heartbeat_interval,
                "cache_heartbeat_minimal_context": cache_heartbeat_minimal_context,
                "auto_mode": auto_mode,
            }
        }),
    )
    .await
}

pub async fn toggle_cache_heartbeat(
    agent_id: &str,
    max_cache_heartbeat_time: Option<i64>,
) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/toggle-cache-heartbeat",
        &serde_json::json!({
            "agent_id": agent_id,
            "max_cache_heartbeat_time": max_cache_heartbeat_time,
        }),
    )
    .await
}

pub async fn archive_agent(agent_id: &str) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/archive-agent",
        &serde_json::json!({ "agent_id": agent_id }),
    )
    .await
}

pub async fn unarchive_agent(agent_id: &str) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/unarchive-agent",
        &serde_json::json!({ "agent_id": agent_id }),
    )
    .await
}

pub async fn delete_agent(agent_id: &str) -> Result<Agent, ApiError> {
    post_mutation(
        "/agent/delete-agent",
        &serde_json::json!({ "agent_id": agent_id }),
    )
    .await
}

pub async fn command_agent(agent_id: &str, command: AgentCommand) -> Result<(), ApiError> {
    post_mutation_unit(
        "/agent/command-agent",
        &serde_json::json!({ "agent_id": agent_id, "agent_command": command.as_str() }),
    )
    .await
}

pub async fn user_message_cut_in(inbox_id: i64) -> Result<(), ApiError> {
    post_mutation_unit(
        "/agent/user-message-cut-in",
        &serde_json::json!({ "inbox_id": inbox_id }),
    )
    .await
}

pub async fn cancel_async_tool(
    agent_id: &str,
    async_tool_execution_id: &str,
) -> Result<(), ApiError> {
    post_mutation_unit(
        "/agent/cancel-async-tool",
        &serde_json::json!({
            "agent_id": agent_id,
            "async_tool_execution_id": async_tool_execution_id,
        }),
    )
    .await
}

pub async fn resolve_tool_interaction(
    agent_id: &str,
    interaction_id: i64,
    interaction_result: &crate::models::InteractionResult,
) -> Result<(), ApiError> {
    post_mutation_unit(
        "/agent/resolve-tool-interaction",
        &serde_json::json!({
            "agent_id": agent_id,
            "interaction_id": interaction_id,
            "interaction_result": interaction_result,
        }),
    )
    .await
}

pub async fn message_agent(
    agent_id: &str,
    text: &str,
    attachments: &[crate::attachments::OutgoingAttachment],
) -> Result<(), ApiError> {
    let form = FormData::new().map_err(js_error)?;
    form.append_with_str("agent_id", agent_id)
        .map_err(js_error)?;
    form.append_with_str("text", text).map_err(js_error)?;
    for attachment in attachments {
        form.append_with_blob_and_filename("media", &attachment.file, &attachment.file.name())
            .map_err(js_error)?;
        if let Some(preview) = &attachment.preview {
            form.append_with_blob_and_filename("preview", preview, "preview.webp")
                .map_err(js_error)?;
        }
    }
    request("/agent/message-agent", Payload::Multipart(form), true)
        .await
        .map(|_| ())
}

pub fn media_url(media_id: &str) -> Result<String, ApiError> {
    let media_id = String::from(js_sys::encode_uri_component(media_id));
    api_url(&format!("/blob/get-media/{media_id}"))
}

pub fn preview_url(media_id: &str) -> Result<String, ApiError> {
    let media_id = String::from(js_sys::encode_uri_component(media_id));
    api_url(&format!("/blob/get-preview/{media_id}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

/// 按行解码 SSE，支持任意网络分块、CRLF、多事件和 UTF-8 字符跨界。
#[derive(Default)]
pub struct SseDecoder {
    bytes: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    ready: VecDeque<SseFrame>,
}

impl SseDecoder {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseFrame>, ApiError> {
        self.bytes.extend_from_slice(chunk);
        if self.bytes.len() > MAX_SSE_BUFFER_SIZE {
            return Err(ApiError("单个 SSE 事件超过 16 MiB，已停止接收".to_owned()));
        }

        let mut consumed = 0;
        while let Some(relative_end) = self.bytes[consumed..]
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let end = consumed + relative_end;
            let mut line = &self.bytes[consumed..end];
            if line.last() == Some(&b'\r') {
                line = &line[..line.len() - 1];
            }
            let line = String::from_utf8(line.to_vec())
                .map_err(|_| ApiError("SSE 包含无效 UTF-8".to_owned()))?;
            consumed = end + 1;
            self.push_line(&line);
        }
        if consumed > 0 {
            self.bytes.drain(..consumed);
        }
        Ok(self.ready.drain(..).collect())
    }

    fn push_line(&mut self, line: &str) {
        if line.is_empty() {
            if !self.data.is_empty() {
                self.ready.push_back(SseFrame {
                    event: self.event.take(),
                    data: self.data.join("\n"),
                });
                self.data.clear();
            }
            self.event = None;
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => self.data.push(value.to_owned()),
            _ => {}
        }
    }
}

pub enum SseItem {
    Event(Value),
    Closed(Option<ApiError>),
}

pub struct SseConnection {
    stream: Pin<Box<dyn Stream<Item = Result<JsValue, JsValue>>>>,
    decoder: SseDecoder,
    frames: VecDeque<SseFrame>,
}

impl SseConnection {
    pub async fn connect_cancellable<B: Serialize>(
        path: &str,
        body: &B,
        controller: &AbortController,
    ) -> Result<Self, ApiError> {
        Self::connect_payload(
            path,
            Payload::Json(serde_json::to_string(body)?),
            Some(controller),
        )
        .await
    }

    pub async fn connect_empty(path: &str) -> Result<Self, ApiError> {
        Self::connect_payload(path, Payload::Empty, None).await
    }

    async fn connect_payload(
        path: &str,
        payload: Payload,
        controller: Option<&AbortController>,
    ) -> Result<Self, ApiError> {
        let url = api_url(path)?;
        let headers = Headers::new().map_err(js_error)?;
        headers
            .set("Accept", "text/event-stream")
            .map_err(js_error)?;
        let options = RequestInit::new();
        options.set_method("POST");
        options.set_headers(&headers);
        if let Some(controller) = controller {
            options.set_signal(Some(&controller.signal()));
        }
        if let Payload::Json(body) = &payload {
            headers
                .set("Content-Type", "application/json")
                .map_err(js_error)?;
            options.set_body(&JsValue::from_str(body));
        }
        let request = Request::new_with_str_and_init(&url, &options).map_err(js_error)?;
        let response = JsFuture::from(window()?.fetch_with_request(&request))
            .await
            .map_err(js_error)?
            .dyn_into::<Response>()
            .map_err(js_error)?;
        if !response.ok() {
            let status = response.status();
            return Err(ApiError(format!("监听接口返回 HTTP {status}")));
        }
        let body = response
            .body()
            .ok_or_else(|| ApiError("浏览器未提供 SSE ReadableStream".to_owned()))?;
        Ok(Self {
            stream: Box::pin(ReadableStream::from_raw(body).into_stream()),
            decoder: SseDecoder::default(),
            frames: VecDeque::new(),
        })
    }

    async fn next_event(&mut self) -> Result<Option<SseFrame>, ApiError> {
        loop {
            if let Some(frame) = self.frames.pop_front() {
                return Ok(Some(frame));
            }
            match self.stream.next().await {
                Some(Ok(chunk)) => {
                    let chunk = js_sys::Uint8Array::new(&chunk);
                    let mut bytes = vec![0; chunk.length() as usize];
                    chunk.copy_to(&mut bytes);
                    let frames = self.decoder.push(&bytes)?;
                    self.frames.extend(frames);
                }
                Some(Err(error)) => return Err(js_error(error)),
                None => return Ok(None),
            }
        }
    }

    pub async fn pump(mut self, sender: mpsc::UnboundedSender<SseItem>) {
        loop {
            let item = match self.next_event().await {
                Ok(Some(frame)) if frame.event.as_deref() == Some("error") => {
                    let error = serde_json::from_str::<Value>(&frame.data)
                        .ok()
                        .and_then(|body| body.get("error")?.as_str().map(str::to_owned))
                        .unwrap_or(frame.data);
                    SseItem::Closed(Some(ApiError(error)))
                }
                Ok(Some(frame)) => match serde_json::from_str(&frame.data) {
                    Ok(event) => SseItem::Event(event),
                    Err(error) => {
                        SseItem::Closed(Some(ApiError(format!("无法解析 SSE 事件：{error}"))))
                    }
                },
                Ok(None) => SseItem::Closed(None),
                Err(error) => SseItem::Closed(Some(error)),
            };
            let closed = matches!(item, SseItem::Closed(_));
            if sender.unbounded_send(item).is_err() || closed {
                break;
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn request_animation_frame(callback: impl FnOnce(f64) + 'static) {
    if let Some(window) = web_sys::window() {
        let callback = Closure::once_into_js(callback);
        let _ = window.request_animation_frame(callback.unchecked_ref());
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn request_animation_frame(_callback: impl FnOnce(f64) + 'static) {}

pub fn drain_receiver<T>(receiver: &mut mpsc::UnboundedReceiver<T>) -> (Vec<T>, bool) {
    use futures_util::FutureExt;

    let mut items = Vec::new();
    loop {
        match receiver.next().now_or_never() {
            Some(Some(item)) => items.push(item),
            Some(None) => return (items, false),
            None => return (items, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_javascript_error_objects_do_not_become_error_messages() {
        for text in ["", "  ", "{}", " null ", "undefined"] {
            assert_eq!(normalize_js_error_text(text.to_owned()), None);
        }
        assert_eq!(
            normalize_js_error_text("Failed to fetch".to_owned()),
            Some("Failed to fetch".to_owned())
        );
        assert_eq!(
            normalize_js_error_text("{\"message\":\"network\"}".to_owned()),
            Some("{\"message\":\"network\"}".to_owned())
        );
    }

    #[test]
    fn sse_decoder_handles_every_byte_boundary_and_multiple_frames() {
        let input = concat!(
            ": keep-alive\r\n\r\n",
            "data:{\"text\":\"你好，world 🦀\"}\r\n\r\n",
            "event: error\n",
            "data:{\"error\":\"lagged\"}\n\n"
        );
        let mut decoder = SseDecoder::default();
        let mut frames = Vec::new();
        for byte in input.as_bytes() {
            frames.extend(decoder.push(&[*byte]).unwrap());
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].event, None);
        assert_eq!(frames[0].data, "{\"text\":\"你好，world 🦀\"}");
        assert_eq!(frames[1].event.as_deref(), Some("error"));
        assert_eq!(frames[1].data, "{\"error\":\"lagged\"}");
    }

    #[test]
    fn sse_decoder_joins_data_lines_and_ignores_comments() {
        let mut decoder = SseDecoder::default();
        assert!(
            decoder
                .push(b": comment\ndata: first\n")
                .unwrap()
                .is_empty()
        );
        let frames = decoder.push(b"data: second\n\ndata: next\n\n").unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].data, "first\nsecond");
        assert_eq!(frames[1].data, "next");
    }
}
