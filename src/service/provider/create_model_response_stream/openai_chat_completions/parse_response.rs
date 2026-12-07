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
        ManufacturerTag::Deepseek => usage.prompt_cache_hit_tokens.or_else(|| {
            details.and_then(|details| {
                details
                    .prompt_cache_hit_tokens
                    .or(details.cached_tokens)
                    .or(details.cache_read_input_tokens)
                    .or(details
                        .prompt_cache_miss_tokens
                        .map(|miss| usage.prompt_tokens.saturating_sub(miss).max(0)))
            })
        }),
        ManufacturerTag::ZAi => details.and_then(|details| details.cached_tokens),
        ManufacturerTag::InclusionAi => {
            details.and_then(|details| details.cached_tokens.or(details.cache_read_input_tokens))
        }
    };

    let cache_miss_tokens = match model.manufacturer_tag() {
        ManufacturerTag::Deepseek => usage
            .prompt_cache_miss_tokens
            .or_else(|| details.and_then(|details| details.prompt_cache_miss_tokens))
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
    /// DeepSeek 原生 API 还会在 usage 顶层返回缓存统计。
    prompt_cache_hit_tokens: Option<i32>,
    prompt_cache_miss_tokens: Option<i32>,
}

#[derive(Deserialize)]
struct RawPromptTokenDetails {
    cached_tokens: Option<i32>,
    prompt_cache_hit_tokens: Option<i32>,
    prompt_cache_miss_tokens: Option<i32>,
    cache_read_input_tokens: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::provider_store::create_provider_store;

    fn deepseek_model() -> crate::service::provider_store::types::Model {
        create_provider_store().providers()[0]
            .models()
            .iter()
            .find(|model| model.id() == "deepseek/deepseek-v4.1-flash")
            .unwrap()
            .clone()
    }

    fn usage(
        prompt_tokens: i32,
        details: Option<RawPromptTokenDetails>,
        prompt_cache_hit_tokens: Option<i32>,
        prompt_cache_miss_tokens: Option<i32>,
    ) -> RawUsage {
        RawUsage {
            prompt_tokens,
            completion_tokens: 1,
            prompt_tokens_details: details,
            prompt_cache_hit_tokens,
            prompt_cache_miss_tokens,
        }
    }

    #[test]
    fn commandcode_nested_cached_tokens_are_parsed() {
        let model = deepseek_model();
        let usage = usage(
            1808,
            Some(RawPromptTokenDetails {
                cached_tokens: Some(1280),
                prompt_cache_hit_tokens: None,
                prompt_cache_miss_tokens: None,
                cache_read_input_tokens: None,
            }),
            None,
            None,
        );
        assert_eq!(
            parse_cache_usage(&model, &usage).unwrap(),
            (Some(1280), Some(528))
        );
    }

    #[test]
    fn commandcode_stream_usage_json_parses_nested_cached_tokens() {
        let model = deepseek_model();
        let usage: RawUsage = serde_json::from_str(
            r#"{
                "prompt_tokens": 1808,
                "completion_tokens": 1,
                "total_tokens": 1809,
                "prompt_tokens_details": { "cached_tokens": 1280 },
                "completion_tokens_details": { "reasoning_tokens": 0 }
            }"#,
        )
        .unwrap();
        assert_eq!(
            parse_cache_usage(&model, &usage).unwrap(),
            (Some(1280), Some(528))
        );
    }

    #[test]
    fn deepseek_top_level_cache_tokens_take_precedence() {
        let model = deepseek_model();
        let usage = usage(
            1808,
            Some(RawPromptTokenDetails {
                cached_tokens: Some(0),
                prompt_cache_hit_tokens: None,
                prompt_cache_miss_tokens: None,
                cache_read_input_tokens: None,
            }),
            Some(1536),
            Some(272),
        );
        assert_eq!(
            parse_cache_usage(&model, &usage).unwrap(),
            (Some(1536), Some(272))
        );
    }
}
