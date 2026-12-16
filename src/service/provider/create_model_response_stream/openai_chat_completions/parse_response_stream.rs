use std::time::Duration;

use futures_util::{StreamExt, TryStreamExt};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    service::provider::ModelResponseStream,
    types::{
        AbstractCotMessage, AbstractOutputMessage, ModelResponseDelta, ModelResponseUsage,
        NetworkParameter,
    },
};

use super::{
    super::sse_decoder::{SseDecoder, SseEvent},
    super::{CreateStreamRequestError, read_response_body},
    compat::ResponseAdapter,
    parse_response::{RawUsage, parse_cache_usage, parse_finish_reason, parse_reasoning_usage},
};

struct ResponseStreamState<S> {
    byte_stream: S,
    decoder: SseDecoder,
    adapter: ResponseAdapter,
    url: String,
    first_token_timeout: Duration,
    sse_timeout: Duration,
    waiting_for_first_chunk: bool,
    finished: bool,
}

/// 将 Chat Completions HTTP 响应转换为统一增量响应流
pub(super) async fn parse_response_stream(
    adapter: ResponseAdapter,
    reqwest_response: reqwest::Response,
    network_parameter: &NetworkParameter,
) -> Result<ModelResponseStream, CreateStreamRequestError> {
    let url = reqwest_response.url().to_string();
    let status = reqwest_response.status();
    let first_token_timeout =
        Duration::from_millis(network_parameter.streaming_first_token_timeout);
    if !status.is_success() {
        if matches!(
            status,
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
        ) {
            return Err(http_status_error(status, &[]));
        }
        let body = read_response_body(reqwest_response, Some(first_token_timeout)).await?;
        return Err(http_status_error(status, &body));
    }

    let state = ResponseStreamState {
        byte_stream: reqwest_response.bytes_stream(),
        decoder: SseDecoder::new(),
        adapter,
        url,
        first_token_timeout,
        sse_timeout: Duration::from_millis(network_parameter.streaming_sse_timeout),
        waiting_for_first_chunk: true,
        finished: false,
    };

    // 每个 HTTP 分块可能解出零个或多个 SSE 事件，因此先产生增量批次，再展开为单增量流。
    // 每次等待字节都重新应用当前阶段的超时，但响应流整体没有总时限。
    let chunks = futures_util::stream::try_unfold(state, |mut state| async move {
        if state.finished {
            return Ok(None);
        }

        let timeout = if state.waiting_for_first_chunk {
            state.first_token_timeout
        } else {
            state.sse_timeout
        };
        let next_chunk = tokio::time::timeout(timeout, state.byte_stream.next())
            .await
            .map_err(|_| CreateStreamRequestError::RequestTimeout)?;

        match next_chunk {
            Some(Ok(chunk)) => {
                if !chunk.is_empty() {
                    state.waiting_for_first_chunk = false;
                }
                let events = state.decoder.push(&chunk).map_err(invalid_sse_utf8)?;
                let mut deltas = Vec::new();
                state.finished = append_event_deltas(&mut state.adapter, events, &mut deltas)?;
                Ok(Some((deltas, state)))
            }
            Some(Err(error)) => Err(if error.is_timeout() {
                CreateStreamRequestError::RequestTimeout
            } else {
                CreateStreamRequestError::ConnectionError {
                    url: state.url.clone(),
                }
            }),
            None => {
                state.finished = true;
                let events = std::mem::take(&mut state.decoder)
                    .finish()
                    .map_err(invalid_sse_utf8)?;
                let mut deltas = Vec::new();
                let finished = append_event_deltas(&mut state.adapter, events, &mut deltas)?;
                if !finished {
                    append_standard_deltas(state.adapter.finish()?, &mut deltas)?;
                }
                Ok(Some((deltas, state)))
            }
        }
    });

    let response_stream = chunks
        .map_ok(|deltas| {
            futures_util::stream::iter(
                deltas
                    .into_iter()
                    .map(Ok::<ModelResponseDelta, CreateStreamRequestError>),
            )
        })
        .try_flatten();

    Ok(Box::pin(response_stream))
}

fn http_status_error(status: reqwest::StatusCode, body: &[u8]) -> CreateStreamRequestError {
    // 认证失败不会因重试而恢复，必须与可重试的服务端繁忙或 5xx 区分开。
    if matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
    ) {
        CreateStreamRequestError::InvalidApiKey
    } else {
        CreateStreamRequestError::HttpStatusError {
            status_code: status.as_u16(),
            body: String::from_utf8_lossy(body).into_owned(),
        }
    }
}

/// 先将一批 SSE 事件标准化，再交给标准解析器追加统一增量。
fn append_event_deltas(
    adapter: &mut ResponseAdapter,
    events: Vec<SseEvent>,
    deltas: &mut Vec<ModelResponseDelta>,
) -> Result<bool, CreateStreamRequestError> {
    for event in events {
        if event.data == "[DONE]" {
            append_standard_deltas(adapter.finish()?, deltas)?;
            return Ok(true);
        }
        let data = serde_json::from_str(&event.data).map_err(|error| {
            CreateStreamRequestError::InvalidResponse {
                message: format!("failed to decode provider chat completion chunk: {error}"),
            }
        })?;
        append_standard_deltas(adapter.normalize(data)?, deltas)?;
    }
    Ok(false)
}

fn append_standard_deltas(
    chunks: Vec<Value>,
    deltas: &mut Vec<ModelResponseDelta>,
) -> Result<(), CreateStreamRequestError> {
    for chunk in chunks {
        deltas.extend(parse_response_data(chunk)?);
    }
    Ok(())
}

/// 将一条标准 Chat Completions JSON 响应块转换为统一响应增量。
fn parse_response_data(data: Value) -> Result<Vec<ModelResponseDelta>, CreateStreamRequestError> {
    let completion: RawStreamCompletion = serde_json::from_value(data).map_err(|error| {
        CreateStreamRequestError::InvalidResponse {
            message: format!("failed to decode standard chat completion chunk: {error}"),
        }
    })?;
    let mut deltas = Vec::new();

    if let Some(choice) = completion.choices.into_iter().next() {
        let delta = choice.delta;
        // 部分线路/场景会把思维链放在非标准字段中。与 OpenCode 一致，
        // 依次尝试 reasoning_content、reasoning、reasoning_text，空字符串不参与回退。
        let reasoning = delta
            .reasoning_content
            .filter(|text| !text.is_empty())
            .or(delta.reasoning.filter(|text| !text.is_empty()))
            .or(delta.reasoning_text.filter(|text| !text.is_empty()));
        if let Some(text) = reasoning {
            deltas.push(ModelResponseDelta::Cot(AbstractCotMessage { text }));
        }
        if let Some(text) = delta.content {
            deltas.push(ModelResponseDelta::Output(AbstractOutputMessage { text }));
        }

        for tool_call in delta.tool_calls.unwrap_or_default() {
            if let Some(kind) = tool_call.kind
                && kind != "function"
            {
                return Err(CreateStreamRequestError::InvalidResponse {
                    message: format!("unsupported tool call type: {kind}"),
                });
            }

            if let Some(text) = tool_call.id {
                deltas.push(ModelResponseDelta::ToolCallId {
                    index: tool_call.index,
                    text,
                });
            }
            if let Some(text) = tool_call.function.name {
                deltas.push(ModelResponseDelta::ToolCallName {
                    index: tool_call.index,
                    text,
                });
            }
            if let Some(text) = tool_call.function.arguments {
                deltas.push(ModelResponseDelta::ToolCallArguments {
                    index: tool_call.index,
                    text,
                });
            }
        }

        if let Some(reason) = choice.finish_reason {
            deltas.push(ModelResponseDelta::Finish(parse_finish_reason(&reason)?));
        }
    }

    if let Some(usage) = completion.usage {
        let (cache_hit_tokens, cache_miss_tokens) = parse_cache_usage(&usage);
        deltas.push(ModelResponseDelta::Usage(ModelResponseUsage {
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.completion_tokens,
            cache_hit_tokens,
            cache_miss_tokens,
            reasoning_tokens: parse_reasoning_usage(&usage),
        }));
    }

    Ok(deltas)
}

/// 将 SSE 解码器的 UTF-8 错误转换为统一响应错误
fn invalid_sse_utf8(error: std::string::FromUtf8Error) -> CreateStreamRequestError {
    CreateStreamRequestError::InvalidResponse {
        message: format!("SSE stream is not valid UTF-8: {error}"),
    }
}

#[derive(Deserialize)]
struct RawStreamCompletion {
    #[serde(default)]
    choices: Vec<RawStreamChoice>,
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct RawStreamChoice {
    #[serde(default)]
    delta: RawStreamDelta,
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawStreamDelta {
    content: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    reasoning_text: Option<String>,
    tool_calls: Option<Vec<RawStreamToolCall>>,
}

#[derive(Deserialize)]
struct RawStreamToolCall {
    index: i64,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    function: RawStreamFunctionCall,
}

#[derive(Default, Deserialize)]
struct RawStreamFunctionCall {
    name: Option<String>,
    arguments: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(data: Value) -> Vec<ModelResponseDelta> {
        parse_response_data(data).unwrap()
    }

    fn cot_text(deltas: &[ModelResponseDelta]) -> &str {
        let [ModelResponseDelta::Cot(cot)] = deltas else {
            panic!("expected one Cot delta");
        };
        &cot.text
    }

    #[test]
    fn usage_only_chunks_include_reasoning_tokens() {
        let deltas = parse(serde_json::json!({
            "choices": [],
            "usage": {
                "prompt_tokens": 100,
                "completion_tokens": 30,
                "prompt_tokens_details": { "cached_tokens": 64 },
                "completion_tokens_details": { "reasoning_tokens": 12 }
            }
        }));
        assert_eq!(deltas.len(), 1);
        let ModelResponseDelta::Usage(usage) = &deltas[0] else {
            panic!("expected a usage delta");
        };
        assert_eq!(usage.prompt_tokens, 100);
        assert_eq!(usage.completion_tokens, 30);
        assert_eq!(usage.cache_hit_tokens, Some(64));
        assert_eq!(usage.cache_miss_tokens, Some(36));
        assert_eq!(usage.reasoning_tokens, Some(12));
    }

    #[test]
    fn nonstandard_reasoning_field_is_parsed_as_cot() {
        assert_eq!(
            cot_text(&parse(serde_json::json!({
                "choices": [{ "delta": { "reasoning": "thinking" } }]
            }))),
            "thinking"
        );
    }

    #[test]
    fn reasoning_text_field_is_parsed_as_cot() {
        assert_eq!(
            cot_text(&parse(serde_json::json!({
                "choices": [{ "delta": { "reasoning_text": "thinking" } }]
            }))),
            "thinking"
        );
    }

    #[test]
    fn standard_reasoning_content_takes_precedence_over_fallbacks() {
        assert_eq!(
            cot_text(&parse(serde_json::json!({
                "choices": [{
                    "delta": {
                        "reasoning_content": "standard",
                        "reasoning": "fallback",
                        "reasoning_text": "text-fallback"
                    }
                }]
            }))),
            "standard"
        );
    }

    #[test]
    fn empty_reasoning_fields_fall_back_to_next_field() {
        assert_eq!(
            cot_text(&parse(serde_json::json!({
                "choices": [{
                    "delta": {
                        "reasoning_content": "",
                        "reasoning": "fallback",
                        "reasoning_text": "text-fallback"
                    }
                }]
            }))),
            "fallback"
        );
        assert_eq!(
            cot_text(&parse(serde_json::json!({
                "choices": [{
                    "delta": {
                        "reasoning_content": "",
                        "reasoning": "",
                        "reasoning_text": "text-fallback"
                    }
                }]
            }))),
            "text-fallback"
        );
    }

    #[test]
    fn rejected_credentials_are_distinct_from_retryable_server_errors() {
        for status in [
            reqwest::StatusCode::UNAUTHORIZED,
            reqwest::StatusCode::FORBIDDEN,
        ] {
            assert!(matches!(
                http_status_error(status, b"invalid key"),
                CreateStreamRequestError::InvalidApiKey
            ));
        }

        assert!(matches!(
            http_status_error(reqwest::StatusCode::SERVICE_UNAVAILABLE, b"try later"),
            CreateStreamRequestError::HttpStatusError { status_code: 503, body }
                if body == "try later"
        ));
    }
}
