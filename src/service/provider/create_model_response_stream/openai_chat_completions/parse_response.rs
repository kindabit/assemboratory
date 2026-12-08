use serde::Deserialize;

use crate::{service::provider::CreateStreamRequestError, types::ModelResponseFinishReason};

/// 从标准 OpenAI usage 中提取缓存命中量，并推导未命中量。
/// 非标准字段已在响应适配层统一为 prompt_tokens_details.cached_tokens。
pub fn parse_cache_usage(usage: &RawUsage) -> (Option<i32>, Option<i32>) {
    let cache_hit_tokens = usage
        .prompt_tokens_details
        .as_ref()
        .and_then(|details| details.cached_tokens);
    let cache_miss_tokens =
        cache_hit_tokens.map(|hit| usage.prompt_tokens.saturating_sub(hit).max(0));
    (cache_hit_tokens, cache_miss_tokens)
}

/// 将标准结束原因字符串转换为统一枚举。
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_cached_tokens_are_parsed_and_misses_are_derived() {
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
        assert_eq!(parse_cache_usage(&usage), (Some(1280), Some(528)));
    }

    #[test]
    fn missing_standard_cache_details_produce_no_cache_usage() {
        let usage: RawUsage = serde_json::from_str(
            r#"{
                "prompt_tokens": 100,
                "completion_tokens": 1,
                "prompt_cache_hit_tokens": 64
            }"#,
        )
        .unwrap();
        assert_eq!(parse_cache_usage(&usage), (None, None));
    }
}
