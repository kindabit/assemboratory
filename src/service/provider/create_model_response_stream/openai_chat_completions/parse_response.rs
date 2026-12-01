use serde::Deserialize;

use crate::{
    service::{
        provider::CreateStreamRequestError,
        provider_store::types::{ManufacturerTag, Model},
    },
    types::ModelResponseFinishReason,
};

/// 按 ManufacturerTag 解析提示词缓存命中和未命中 token 数
pub fn parse_cache_usage(
    model: &Model,
    usage: &RawUsage,
) -> Result<(Option<i32>, Option<i32>), CreateStreamRequestError> {
    let details = usage.prompt_tokens_details.as_ref();

    let cache_hit_tokens = match model.manufacturer_tag() {
        ManufacturerTag::Deepseek => details.and_then(|details| {
            details
                .prompt_cache_hit_tokens
                .or(details.cached_tokens)
                .or(details.cache_read_input_tokens)
                .or(details
                    .prompt_cache_miss_tokens
                    .map(|miss| usage.prompt_tokens.saturating_sub(miss).max(0)))
        }),
        ManufacturerTag::ZAi => details.and_then(|details| details.cached_tokens),
        ManufacturerTag::InclusionAi => {
            details.and_then(|details| details.cached_tokens.or(details.cache_read_input_tokens))
        }
    };

    let cache_miss_tokens = match model.manufacturer_tag() {
        ManufacturerTag::Deepseek => details
            .and_then(|details| details.prompt_cache_miss_tokens)
            .or_else(|| cache_hit_tokens.map(|hit| usage.prompt_tokens.saturating_sub(hit).max(0))),
        ManufacturerTag::ZAi | ManufacturerTag::InclusionAi => {
            cache_hit_tokens.map(|hit| usage.prompt_tokens.saturating_sub(hit).max(0))
        }
    };

    Ok((cache_hit_tokens, cache_miss_tokens))
}

/// 将远端结束原因字符串转换为统一枚举
pub fn parse_finish_reason(
    reason: &str,
) -> Result<ModelResponseFinishReason, CreateStreamRequestError> {
    match reason {
        "stop" => Ok(ModelResponseFinishReason::Stop),
        "length" => Ok(ModelResponseFinishReason::Length),
        "content_filter" => Ok(ModelResponseFinishReason::ContentFilter),
        "tool_calls" => Ok(ModelResponseFinishReason::ToolCalls),
        "insufficient_system_resource" => Ok(ModelResponseFinishReason::InsufficientSystemResource),
        "aborted" => Ok(ModelResponseFinishReason::Aborted),
        "sensitive" => Ok(ModelResponseFinishReason::Sensitive),
        "model_context_window_exceeded" => {
            Ok(ModelResponseFinishReason::ModelContextWindowExceeded)
        }
        "network_error" => Ok(ModelResponseFinishReason::NetworkError),
        _ => Err(CreateStreamRequestError::InvalidResponse {
            message: format!("unsupported finish reason: {reason}"),
        }),
    }
}

#[derive(Deserialize)]
pub(super) struct RawUsage {
    pub(super) prompt_tokens: i32,
    pub(super) completion_tokens: i32,
    prompt_tokens_details: Option<RawPromptTokenDetails>,
}

#[derive(Deserialize)]
struct RawPromptTokenDetails {
    cached_tokens: Option<i32>,
    prompt_cache_hit_tokens: Option<i32>,
    prompt_cache_miss_tokens: Option<i32>,
    cache_read_input_tokens: Option<i32>,
}
