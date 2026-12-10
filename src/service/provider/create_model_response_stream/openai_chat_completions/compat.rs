//! OpenAI Chat Completions 标准形态与具体线路方言之间的双向适配。
//!
//! 请求先由标准构造器生成，再在这里按 `(ProviderTag, ModelTag)` 修改请求头和请求体。
//! 响应则先在这里转换成标准 chunk，再交给不认识任何 tag 的标准解析器。
//! 所有组合规则都集中在入口的 tuple match 中，避免把组合属性拆成彼此覆盖的独立字段。

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};

use crate::service::{
    provider::CreateStreamRequestError,
    provider_store::types::{ModelTag, ProviderTag},
};

/// 将标准请求调整为指定 provider/model 组合实际接受的方言。
///
/// reasoning_effort 之类同时受两个 tag 影响的属性，应直接在一个组合分支中处理，
/// 而不是分别应用 provider 和 model 的覆盖项。
pub(super) fn adapt_request(
    provider_tag: ProviderTag,
    model_tag: ModelTag,
    session_id: &str,
    headers: &mut HeaderMap,
    body: &mut Value,
) -> Result<(), CreateStreamRequestError> {
    match (provider_tag, model_tag) {
        // CommandCode 当前已验证的三种线路都接受标准请求头和请求体。
        (
            ProviderTag::CommandCode,
            ModelTag::DeepseekFlash | ModelTag::GlmFlash | ModelTag::LingFlash,
        ) => {}
        (ProviderTag::OpencodeGo, _) => {
            let session_id = HeaderValue::from_str(session_id)
                .map_err(|_| CreateStreamRequestError::InvalidSessionIdHeader)?;
            headers.insert(HeaderName::from_static("x-opencode-session"), session_id);
        }
        (ProviderTag::DeepSeek, ModelTag::DeepseekFlash) => {
            // DeepSeek 官方使用 none 表示关闭思考，而不是内部预设使用的 off。
            if body.get("reasoning_effort").and_then(Value::as_str) == Some("off") {
                body["reasoning_effort"] = json!("none");
            }
        }
        (ProviderTag::KimiForCodingCN, ModelTag::KimiK31Pro) => {
            // Kimi Code Plan 要求稳定的会话缓存键，并在思考模式下保留工具调用的思维链字段。
            body["prompt_cache_key"] = json!(session_id);
            rename_max_tokens(body);
            ensure_kimi_tool_call_reasoning(body);
        }
        (ProviderTag::MiniMaxTokenPlanCN, ModelTag::MiniMaxM4) => {
            // M4 强制开启思考；显式拆分 reasoning_content，避免正文混入 <think> 标签。
            body["thinking"] = json!({ "type": "adaptive" });
            body["reasoning_split"] = json!(true);
            rename_max_tokens(body);
        }
        // 未登记特殊规则的组合按标准格式处理。
        _ => {}
    }
    Ok(())
}

fn rename_max_tokens(body: &mut Value) {
    let Some(body) = body.as_object_mut() else {
        return;
    };
    if let Some(max_tokens) = body.remove("max_tokens") {
        body.insert("max_completion_tokens".to_owned(), max_tokens);
    }
}

fn ensure_kimi_tool_call_reasoning(body: &mut Value) {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages {
        let Some(message) = message.as_object_mut() else {
            continue;
        };
        let is_tool_call = message.get("role").and_then(Value::as_str) == Some("assistant")
            && message
                .get("tool_calls")
                .and_then(Value::as_array)
                .is_some_and(|tool_calls| !tool_calls.is_empty());
        if is_tool_call {
            message
                .entry("reasoning_content".to_owned())
                .or_insert_with(|| json!(""));
        }
    }
}

/// 单条响应流的方言标准化器。
///
/// 接口允许一条输入产生零条或多条标准 chunk，并允许在流结束时排出缓冲数据。
/// 当前线路只需逐条改写字段；未来遇到必须跨 chunk 补全信息的方言时，状态应保存在
/// 此结构中，而不能泄漏到标准解析器。
pub(super) struct ResponseAdapter {
    provider_tag: ProviderTag,
    model_tag: ModelTag,
}

impl ResponseAdapter {
    pub(super) fn new(provider_tag: ProviderTag, model_tag: ModelTag) -> Self {
        Self {
            provider_tag,
            model_tag,
        }
    }

    /// 将一条完整的 provider JSON chunk 转换成零条或多条标准 JSON chunk。
    pub(super) fn normalize(
        &mut self,
        mut data: Value,
    ) -> Result<Vec<Value>, CreateStreamRequestError> {
        match (self.provider_tag, self.model_tag) {
            (ProviderTag::CommandCode | ProviderTag::DeepSeek, ModelTag::DeepseekFlash) => {
                normalize_deepseek_usage(&mut data)?;
            }
            (ProviderTag::CommandCode, ModelTag::GlmFlash) => {}
            (ProviderTag::CommandCode, ModelTag::LingFlash) => {
                normalize_commandcode_ling_usage(&mut data)?;
            }
            (ProviderTag::KimiForCodingCN, ModelTag::KimiK31Pro) => {
                normalize_kimi_usage(&mut data)?;
            }
            // 这些线路返回标准 OpenAI Chat Completions 响应。
            (ProviderTag::OpencodeGo, _)
            | (ProviderTag::MiniMaxTokenPlanCN, ModelTag::MiniMaxM4) => {}
            _ => {}
        }
        Ok(vec![data])
    }

    /// 排出依赖后续输入的标准 chunk；当前适配器没有跨 chunk 缓冲。
    pub(super) fn finish(&mut self) -> Result<Vec<Value>, CreateStreamRequestError> {
        Ok(Vec::new())
    }
}

/// DeepSeek 线路的缓存统计可能位于 usage 顶层或使用多种嵌套别名。
/// 统一写成标准的 prompt_tokens_details.cached_tokens，缺失量由标准解析器推导。
fn normalize_deepseek_usage(data: &mut Value) -> Result<(), CreateStreamRequestError> {
    let Some(usage) = data.get_mut("usage").and_then(Value::as_object_mut) else {
        return Ok(());
    };

    let prompt_tokens = integer_field(usage, "prompt_tokens");
    let top_level_hit = integer_field(usage, "prompt_cache_hit_tokens");
    let top_level_miss = integer_field(usage, "prompt_cache_miss_tokens");
    let details = usage
        .get("prompt_tokens_details")
        .and_then(Value::as_object);
    let nested_hit = details.and_then(|details| integer_field(details, "prompt_cache_hit_tokens"));
    let nested_cached = details.and_then(|details| integer_field(details, "cached_tokens"));
    let nested_cache_read =
        details.and_then(|details| integer_field(details, "cache_read_input_tokens"));
    let nested_miss =
        details.and_then(|details| integer_field(details, "prompt_cache_miss_tokens"));

    let cache_hit = top_level_hit
        .or(nested_hit)
        .or(nested_cached)
        .or(nested_cache_read)
        .or_else(|| {
            top_level_miss
                .or(nested_miss)
                .zip(prompt_tokens)
                .map(|(miss, prompt)| prompt.saturating_sub(miss).max(0))
        });
    if let Some(cache_hit) = cache_hit {
        insert_cached_tokens(usage, cache_hit)?;
    }
    Ok(())
}

/// Kimi 的部分响应把缓存命中量放在 usage.cached_tokens，统一为 OpenAI 嵌套字段。
fn normalize_kimi_usage(data: &mut Value) -> Result<(), CreateStreamRequestError> {
    let Some(usage) = data.get_mut("usage").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let cache_hit = integer_field(usage, "cached_tokens");
    if let Some(cache_hit) = cache_hit {
        insert_cached_tokens(usage, cache_hit)?;
    }
    Ok(())
}

/// Ling 线路把缓存命中量命名为 cache_read_input_tokens。
fn normalize_commandcode_ling_usage(data: &mut Value) -> Result<(), CreateStreamRequestError> {
    let Some(usage) = data.get_mut("usage").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let cache_hit = usage
        .get("prompt_tokens_details")
        .and_then(Value::as_object)
        .and_then(|details| {
            integer_field(details, "cached_tokens")
                .or_else(|| integer_field(details, "cache_read_input_tokens"))
        });
    if let Some(cache_hit) = cache_hit {
        insert_cached_tokens(usage, cache_hit)?;
    }
    Ok(())
}

fn integer_field(object: &Map<String, Value>, field: &str) -> Option<i64> {
    object.get(field).and_then(Value::as_i64)
}

fn insert_cached_tokens(
    usage: &mut Map<String, Value>,
    cache_hit: i64,
) -> Result<(), CreateStreamRequestError> {
    if usage
        .get("prompt_tokens_details")
        .is_none_or(Value::is_null)
    {
        usage.insert("prompt_tokens_details".to_owned(), json!({}));
    }
    let details = usage
        .get_mut("prompt_tokens_details")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| CreateStreamRequestError::InvalidResponse {
            message: "usage.prompt_tokens_details must be an object or null".to_owned(),
        })?;
    details.insert("cached_tokens".to_owned(), Value::from(cache_hit));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_headers(
        provider_tag: ProviderTag,
        model_tag: ModelTag,
        session_id: &str,
    ) -> Result<HeaderMap, CreateStreamRequestError> {
        let mut headers = HeaderMap::new();
        let mut body = json!({});
        adapt_request(provider_tag, model_tag, session_id, &mut headers, &mut body)?;
        Ok(headers)
    }

    fn adapted_body(provider_tag: ProviderTag, model_tag: ModelTag, mut body: Value) -> Value {
        adapt_request(
            provider_tag,
            model_tag,
            "agent-session",
            &mut HeaderMap::new(),
            &mut body,
        )
        .unwrap();
        body
    }

    #[test]
    fn deepseek_off_preset_uses_none() {
        let body = adapted_body(
            ProviderTag::DeepSeek,
            ModelTag::DeepseekFlash,
            json!({ "reasoning_effort": "off" }),
        );
        assert_eq!(body["reasoning_effort"], "none");
    }

    #[test]
    fn kimi_request_preserves_session_cache_and_tool_call_reasoning() {
        let body = adapted_body(
            ProviderTag::KimiForCodingCN,
            ModelTag::KimiK31Pro,
            json!({
                "max_tokens": 32,
                "messages": [
                    {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call-1",
                            "type": "function",
                            "function": { "name": "echo", "arguments": "{}" }
                        }]
                    },
                    {
                        "role": "assistant",
                        "content": "existing",
                        "reasoning_content": "keep me",
                        "tool_calls": [{
                            "id": "call-2",
                            "type": "function",
                            "function": { "name": "echo", "arguments": "{}" }
                        }]
                    },
                    { "role": "assistant", "content": "plain" }
                ]
            }),
        );

        assert_eq!(body["prompt_cache_key"], "agent-session");
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["max_completion_tokens"], 32);
        assert_eq!(body["messages"][0]["reasoning_content"], "");
        assert_eq!(body["messages"][1]["reasoning_content"], "keep me");
        assert!(body["messages"][2].get("reasoning_content").is_none());
    }

    #[test]
    fn minimax_request_uses_adaptive_split_thinking_and_new_token_limit() {
        let body = adapted_body(
            ProviderTag::MiniMaxTokenPlanCN,
            ModelTag::MiniMaxM4,
            json!({ "max_tokens": 64, "reasoning_effort": "medium" }),
        );

        assert_eq!(body["thinking"], json!({ "type": "adaptive" }));
        assert_eq!(body["reasoning_split"], true);
        assert_eq!(body["reasoning_effort"], "medium");
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["max_completion_tokens"], 64);
    }

    #[test]
    fn opencode_go_session_header_is_stable_across_requests() {
        let first = request_headers(
            ProviderTag::OpencodeGo,
            ModelTag::DeepseekFlash,
            "agent-session",
        )
        .unwrap();
        let second = request_headers(
            ProviderTag::OpencodeGo,
            ModelTag::DeepseekFlash,
            "agent-session",
        )
        .unwrap();

        for headers in [&first, &second] {
            assert_eq!(
                headers.get("x-opencode-session").unwrap().to_str().unwrap(),
                "agent-session"
            );
        }
    }

    #[test]
    fn commandcode_does_not_add_opencode_session_header() {
        let headers = request_headers(
            ProviderTag::CommandCode,
            ModelTag::DeepseekFlash,
            "agent-session",
        )
        .unwrap();
        assert!(headers.get("x-opencode-session").is_none());
    }

    #[test]
    fn opencode_go_rejects_invalid_session_header() {
        assert!(matches!(
            request_headers(
                ProviderTag::OpencodeGo,
                ModelTag::DeepseekFlash,
                "bad\nsession",
            ),
            Err(CreateStreamRequestError::InvalidSessionIdHeader)
        ));
    }

    fn normalize_with_provider(
        provider_tag: ProviderTag,
        model_tag: ModelTag,
        usage: Value,
    ) -> Value {
        let mut adapter = ResponseAdapter::new(provider_tag, model_tag);
        let chunks = adapter
            .normalize(json!({ "choices": [], "usage": usage }))
            .unwrap();
        assert_eq!(chunks.len(), 1);
        chunks.into_iter().next().unwrap()
    }

    fn normalize(model_tag: ModelTag, usage: Value) -> Value {
        normalize_with_provider(ProviderTag::CommandCode, model_tag, usage)
    }

    #[test]
    fn deepseek_top_level_cache_hit_overrides_nested_cached_tokens() {
        let data = normalize(
            ModelTag::DeepseekFlash,
            json!({
                "prompt_tokens": 1808,
                "completion_tokens": 1,
                "prompt_cache_hit_tokens": 1536,
                "prompt_cache_miss_tokens": 272,
                "prompt_tokens_details": { "cached_tokens": 0 }
            }),
        );
        assert_eq!(
            data["usage"]["prompt_tokens_details"]["cached_tokens"],
            1536
        );
    }

    #[test]
    fn deepseek_nested_cached_tokens_remain_standard() {
        let data = normalize(
            ModelTag::DeepseekFlash,
            json!({
                "prompt_tokens": 1808,
                "completion_tokens": 1,
                "prompt_tokens_details": { "cached_tokens": 1280 }
            }),
        );
        assert_eq!(
            data["usage"]["prompt_tokens_details"]["cached_tokens"],
            1280
        );
    }

    #[test]
    fn ling_cache_read_is_rewritten_to_cached_tokens() {
        let data = normalize(
            ModelTag::LingFlash,
            json!({
                "prompt_tokens": 100,
                "completion_tokens": 1,
                "prompt_tokens_details": { "cache_read_input_tokens": 64 }
            }),
        );
        assert_eq!(data["usage"]["prompt_tokens_details"]["cached_tokens"], 64);
    }

    #[test]
    fn deepseek_official_cache_usage_is_normalized() {
        let data = normalize_with_provider(
            ProviderTag::DeepSeek,
            ModelTag::DeepseekFlash,
            json!({
                "prompt_tokens": 100,
                "completion_tokens": 1,
                "prompt_cache_hit_tokens": 64,
                "prompt_cache_miss_tokens": 36
            }),
        );
        assert_eq!(data["usage"]["prompt_tokens_details"]["cached_tokens"], 64);
    }

    #[test]
    fn kimi_top_level_cached_tokens_are_normalized() {
        let data = normalize_with_provider(
            ProviderTag::KimiForCodingCN,
            ModelTag::KimiK31Pro,
            json!({
                "prompt_tokens": 100,
                "completion_tokens": 1,
                "cached_tokens": 64
            }),
        );
        assert_eq!(data["usage"]["prompt_tokens_details"]["cached_tokens"], 64);
    }

    #[test]
    fn model_tag_controls_whether_provider_specific_aliases_are_interpreted() {
        let data = normalize(
            ModelTag::GlmFlash,
            json!({
                "prompt_tokens": 100,
                "completion_tokens": 1,
                "prompt_cache_hit_tokens": 64
            }),
        );
        assert!(data["usage"].get("prompt_tokens_details").is_none());
    }
}
