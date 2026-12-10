use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use serde_json::{Map, Value, json};

use crate::{
    service::{
        provider::CreateStreamRequestError,
        provider_store::types::{Modality, Model, Preset},
        tool_store::ToolSpec,
    },
    types::{
        AbstractCotMessage, AbstractMedia, AbstractMessage, AbstractOutputMessage,
        AbstractSystemMessage, AbstractToolCallMessage, AbstractToolResultMessage,
        AbstractUserMessage,
    },
};

/// 连续 Cot、Output 和 ToolCall 会合并成一条 assistant 消息，其他消息的相对顺序保持不变
pub(super) fn build_request_body(
    model: &Model,
    tools: &[ToolSpec],
    messages: Vec<AbstractMessage>,
    streaming: bool,
    preset: Preset,
    max_tokens: Option<u32>,
) -> Result<Value, CreateStreamRequestError> {
    crate::service::provider::validate_message_sequence(&messages)?;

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
    if let Some(max_tokens) = max_tokens {
        body.insert("max_tokens".to_string(), json!(max_tokens));
    }

    if streaming {
        body.insert(
            "stream_options".to_string(),
            json!({ "include_usage": true }),
        );
    }

    let tools = tools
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
    for media in media_list {
        let modality = Modality::from_media_mime(&media.mime);
        let supported =
            modality.is_some_and(|modality| model.input_modalities().contains(&modality));
        if !supported {
            return Err(CreateStreamRequestError::UnsupportedMedia {
                model: model.id().to_string(),
                mime: media.mime,
            });
        }

        let url = format!(
            "data:{};base64,{}",
            media.mime,
            BASE64_STANDARD.encode(media.blob),
        );
        let part = match modality {
            Some(Modality::Image) => json!({
                "type": "image_url",
                "image_url": { "url": url },
            }),
            Some(Modality::Video) => json!({
                "type": "video_url",
                "video_url": { "url": url },
            }),
            _ => {
                return Err(CreateStreamRequestError::UnsupportedMedia {
                    model: model.id().to_string(),
                    mime: media.mime,
                });
            }
        };
        parts.push(part);
    }

    // 与 Kimi 官方多模态示例一致，先提供媒体，再提供针对媒体的文本指令。
    if !text.is_empty() {
        parts.push(json!({
            "type": "text",
            "text": text,
        }));
    }

    Ok(Value::Array(parts))
}

fn apply_preset(
    body: &mut Map<String, Value>,
    model: &Model,
    preset: Preset,
) -> Result<(), CreateStreamRequestError> {
    if !model.presets().contains(&preset) {
        return Err(CreateStreamRequestError::UnsupportedPreset {
            model: model.id().to_string(),
            preset,
        });
    }

    let reasoning_effort = match preset {
        Preset::Off => "off",
        Preset::Low => "low",
        Preset::Medium => "medium",
        Preset::High => "high",
        Preset::Max => "max",
    };
    body.insert("reasoning_effort".to_string(), json!(reasoning_effort));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AbstractMedia, AbstractUserMessage};

    #[test]
    fn request_body_uses_only_the_supplied_tool_specs() {
        let providers = crate::service::provider_store::create_provider_store();
        let model = &providers.providers()[0].models()[0];
        let tools = vec![ToolSpec {
            name: "mcp__demo__echo".to_owned(),
            description: "Echo input".to_owned(),
            parameters_schema: json!({"type": "object"}),
        }];
        let body = build_request_body(
            model,
            &tools,
            vec![AbstractMessage::User(AbstractUserMessage {
                text: "hello".to_owned(),
                media_list: Vec::new(),
            })],
            true,
            Preset::Off,
            None,
        )
        .unwrap();
        assert_eq!(body["tools"].as_array().unwrap().len(), 1);
        assert_eq!(body["tools"][0]["function"]["name"], "mcp__demo__echo");
    }

    #[test]
    fn image_and_video_media_use_distinct_content_parts() {
        let providers = crate::service::provider_store::create_provider_store();
        let model = providers
            .providers()
            .iter()
            .find(|provider| provider.id() == "kimi_for_coding_cn")
            .and_then(|provider| provider.get_model_by_id("k3.1-pro"))
            .unwrap();
        let body = build_request_body(
            model,
            &[],
            vec![AbstractMessage::User(AbstractUserMessage {
                text: "describe both".to_owned(),
                media_list: vec![
                    AbstractMedia {
                        mime: "image/png".to_owned(),
                        blob: vec![0, 1],
                    },
                    AbstractMedia {
                        mime: "video/mp4".to_owned(),
                        blob: vec![2, 3],
                    },
                ],
            })],
            true,
            Preset::High,
            None,
        )
        .unwrap();

        let content = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "image_url");
        assert_eq!(content[0]["image_url"]["url"], "data:image/png;base64,AAE=");
        assert_eq!(content[1]["type"], "video_url");
        assert_eq!(content[1]["video_url"]["url"], "data:video/mp4;base64,AgM=");
        assert!(content[1].get("image_url").is_none());
        assert_eq!(content[2]["type"], "text");
    }

    #[test]
    fn max_tokens_is_limited_to_auxiliary_requests() {
        let providers = crate::service::provider_store::create_provider_store();
        let model = &providers.providers()[0].models()[0];
        let tools = Vec::new();
        let messages = || {
            vec![AbstractMessage::User(AbstractUserMessage {
                text: "hello".to_owned(),
                media_list: Vec::new(),
            })]
        };

        let normal =
            build_request_body(model, &tools, messages(), true, Preset::Off, None).unwrap();
        assert!(normal.get("max_tokens").is_none());
        let heartbeat =
            build_request_body(model, &tools, messages(), true, Preset::Off, Some(1)).unwrap();
        assert_eq!(heartbeat["max_tokens"], 1);
    }
}
