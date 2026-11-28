use std::collections::VecDeque;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use serde_json::{Map, Value, json};

use crate::{
    service::{
        provider::CreateStreamRequestError,
        provider_store::types::{
            Model,
            ModelTag,
            Preset
        },
        tool_store::ToolStore
    },
    types::{
        AbstractCotMessage,
        AbstractMedia,
        AbstractMessage,
        AbstractOutputMessage,
        AbstractSystemMessage,
        AbstractToolCallMessage,
        AbstractToolResultMessage,
        AbstractUserMessage
    }
};

/// 连续 Cot、Output 和 ToolCall 会合并成一条 assistant 消息，其他消息的相对顺序保持不变
pub(super) fn build_request_body(
    model: &Model,
    tool_store: &ToolStore,
    messages: Vec<AbstractMessage>,
    streaming: bool,
    preset: Preset,
) -> Result<Value, CreateStreamRequestError> {
    validate_message_sequence(&messages)?;

    let mut request_messages = Vec::new();
    let mut assistant_message: Option<Map<String, Value>> = None;

    for message in messages {
        match message {
            AbstractMessage::System(AbstractSystemMessage { text }) => {
                flush_assistant_message(&mut request_messages, &mut assistant_message);
                request_messages.push(json!({
                    "role": "system",
                    "content": text,
                }));
            }
            AbstractMessage::User(AbstractUserMessage { text, media_list }) => {
                flush_assistant_message(&mut request_messages, &mut assistant_message);
                request_messages.push(json!({
                    "role": "user",
                    "content": build_content(model, text, media_list)?,
                }));
            }
            AbstractMessage::Cot(AbstractCotMessage { text }) => {
                let assistant = assistant_message.get_or_insert_with(new_assistant_message);
                append_text(assistant, "reasoning_content", text);
            }
            AbstractMessage::Output(AbstractOutputMessage { text }) => {
                let assistant = assistant_message.get_or_insert_with(new_assistant_message);
                append_text(assistant, "content", text);
            }
            AbstractMessage::ToolCall(AbstractToolCallMessage {
                id,
                name,
                arguments,
            }) => {
                let assistant = assistant_message.get_or_insert_with(new_assistant_message);
                let tool_call = json!({
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments,
                    },
                });

                match assistant.get_mut("tool_calls") {
                    Some(Value::Array(tool_calls)) => tool_calls.push(tool_call),
                    _ => {
                        assistant.insert("tool_calls".to_string(), json!([tool_call]));
                    }
                }
            }
            AbstractMessage::ToolResult(AbstractToolResultMessage {
                id,
                text,
                media_list,
            }) => {
                flush_assistant_message(&mut request_messages, &mut assistant_message);
                request_messages.push(json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "content": build_content(model, text, media_list)?,
                }));
            }
        }
    }

    flush_assistant_message(&mut request_messages, &mut assistant_message);

    let mut body = Map::new();
    body.insert("model".to_string(), json!(model.id()));
    body.insert("messages".to_string(), Value::Array(request_messages));
    body.insert("stream".to_string(), Value::Bool(streaming));

    if streaming {
        body.insert(
            "stream_options".to_string(),
            json!({ "include_usage": true }),
        );
    }

    let tools = tool_store.definitions()
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters_schema,
                },
            })
        })
        .collect();
    body.insert("tools".to_string(), Value::Array(tools));

    apply_preset(&mut body, model, preset)?;
    Ok(Value::Object(body))
}

/// 校验抽象消息是否构成可发给模型的完整对话轮次
///
/// 忽略尾部 System 后必须以 User 或 ToolResult 结束，每个 ToolCall 必须
/// 按声明顺序得到紧邻的 ToolResult，且结果发送期间不能插入 assistant 内容或新调用
fn validate_message_sequence(
    messages: &[AbstractMessage],
) -> Result<(), CreateStreamRequestError> {
    if !matches!(
        messages
            .iter()
            .rev()
            .find(|message| !matches!(message, AbstractMessage::System(_))),
        Some(AbstractMessage::User(_) | AbstractMessage::ToolResult(_))
    ) {
        return Err(invalid_message_sequence(
            "messages must contain a non-system message and end with User or ToolResult when System messages are ignored",
        ));
    }

    let mut pending_tool_calls = VecDeque::new();
    let mut receiving_tool_results = false;

    for (index, message) in messages.iter().enumerate() {
        match message {
            AbstractMessage::System(_) => {
                if !pending_tool_calls.is_empty() {
                    return Err(invalid_message_sequence(format!(
                        "System at index {index} cannot separate ToolCall messages from their ToolResult messages"
                    )));
                }
            }
            AbstractMessage::User(_) => {
                if !pending_tool_calls.is_empty() {
                    return Err(invalid_message_sequence(format!(
                        "User at index {index} arrives before all ToolCall messages have matching ToolResult messages"
                    )));
                }
            }
            AbstractMessage::Cot(_) | AbstractMessage::Output(_) => {
                if receiving_tool_results && !pending_tool_calls.is_empty() {
                    return Err(invalid_message_sequence(format!(
                        "assistant content at index {index} cannot interrupt ToolResult messages"
                    )));
                }
            }
            AbstractMessage::ToolCall(AbstractToolCallMessage { id, .. }) => {
                if receiving_tool_results && !pending_tool_calls.is_empty() {
                    return Err(invalid_message_sequence(format!(
                        "ToolCall at index {index} cannot be added while an earlier group is receiving ToolResult messages"
                    )));
                }

                receiving_tool_results = false;
                pending_tool_calls.push_back((index, id.as_str()));
            }
            AbstractMessage::ToolResult(AbstractToolResultMessage { id, .. }) => {
                let Some((call_index, expected_id)) = pending_tool_calls.front().copied() else {
                    return Err(invalid_message_sequence(format!(
                        "ToolResult at index {index} has no pending ToolCall"
                    )));
                };

                if id != expected_id {
                    return Err(invalid_message_sequence(format!(
                        "ToolResult at index {index} has ID {id:?}, but ToolCall at index {call_index} expects {expected_id:?}"
                    )));
                }

                pending_tool_calls.pop_front();
                receiving_tool_results = true;
            }
        }
    }

    if let Some((index, id)) = pending_tool_calls.front() {
        return Err(invalid_message_sequence(format!(
            "ToolCall at index {index} with ID {id:?} has no matching ToolResult"
        )));
    }

    Ok(())
}

fn invalid_message_sequence(
    reason: impl Into<String>,
) -> CreateStreamRequestError {
    CreateStreamRequestError::InvalidMessageSequence {
        reason: reason.into(),
    }
}

/// 将尚未写出的 assistant 聚合消息追加到请求消息列表
fn flush_assistant_message(
    messages: &mut Vec<Value>,
    assistant_message: &mut Option<Map<String, Value>>,
) {
    if let Some(message) = assistant_message.take() {
        messages.push(Value::Object(message));
    }
}

fn new_assistant_message() -> Map<String, Value> {
    match json!({
        "role": "assistant",
        "content": null,
    }) {
        Value::Object(message) => message,
        _ => unreachable!("the assistant message literal must be a JSON object"),
    }
}

/// 向 assistant 消息的文本字段追加内容
fn append_text(message: &mut Map<String, Value>, field: &str, text: String) {
    match message.get_mut(field) {
        Some(Value::String(existing)) => existing.push_str(&text),
        _ => {
            message.insert(field.to_string(), Value::String(text));
        }
    }
}

/// 将文本和媒体列表转换为 OpenAI 字符串或多模态内容块
fn build_content(
    model: &Model,
    text: String,
    media_list: Vec<AbstractMedia>,
) -> Result<Value, CreateStreamRequestError> {
    if media_list.is_empty() {
        return Ok(Value::String(text));
    }

    let mut parts = Vec::with_capacity(media_list.len() + 1);
    if !text.is_empty() {
        parts.push(json!({
            "type": "text",
            "text": text,
        }));
    }

    for media in media_list {
        let supported = match model.model_tag() {
            ModelTag::DeepseekFlash | ModelTag::GlmFlash => media.mime.starts_with("image/"),
            ModelTag::LingFlash => false,
        };
        if !supported {
            return Err(
                CreateStreamRequestError::UnsupportedMedia {
                    model: model.id().to_string(),
                    mime: media.mime,
                },
            );
        }

        parts.push(json!({
            "type": "image_url",
            "image_url": {
                "url": format!(
                    "data:{};base64,{}",
                    media.mime,
                    BASE64_STANDARD.encode(media.blob),
                ),
            },
        }));
    }

    Ok(Value::Array(parts))
}

fn apply_preset(
    body: &mut Map<String, Value>,
    model: &Model,
    preset: Preset,
) -> Result<(), CreateStreamRequestError> {
    let reasoning_effort = match preset {
        Preset::Off => "off",
        Preset::Low => "low",
        Preset::Medium => "medium",
        Preset::High => "high",
        Preset::Max => "max",
    };
    let supported = match (model.model_tag(), preset) {
        (
            ModelTag::DeepseekFlash,
            Preset::Off | Preset::Low | Preset::Medium | Preset::High | Preset::Max,
        )
        | (ModelTag::GlmFlash, Preset::Low | Preset::High | Preset::Max)
        | (ModelTag::LingFlash, Preset::Low) => true,
        _ => false,
    };
    if !supported {
        return Err(
            CreateStreamRequestError::UnsupportedPreset {
                model: model.id().to_string(),
                preset,
            },
        );
    }

    body.insert("reasoning_effort".to_string(), json!(reasoning_effort));
    Ok(())
}
