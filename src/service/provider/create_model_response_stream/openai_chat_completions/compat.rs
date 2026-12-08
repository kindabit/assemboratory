//! OpenAI Chat Completions 标准形态与具体线路方言之间的双向适配。
//!
//! 请求先由标准构造器生成，再在这里按 `(ProviderTag, ModelTag)` 修改请求头和请求体。
//! 响应则先在这里转换成标准 chunk，再交给不认识任何 tag 的标准解析器。
//! 所有组合规则都集中在入口的 tuple match 中，避免把组合属性拆成彼此覆盖的独立字段。

use reqwest::header::HeaderMap;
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
    _headers: &mut HeaderMap,
    _body: &mut Value,
) -> Result<(), CreateStreamRequestError> {
    match (provider_tag, model_tag) {
        // CommandCode 当前已验证的三种线路都接受标准请求头和请求体。
        (
            ProviderTag::CommandCode,
            ModelTag::DeepseekFlash | ModelTag::GlmFlash | ModelTag::LingFlash,
        ) => {}
    }
    Ok(())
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
            (ProviderTag::CommandCode, ModelTag::DeepseekFlash) => {
                normalize_commandcode_deepseek_usage(&mut data)?;
            }
            (ProviderTag::CommandCode, ModelTag::GlmFlash) => {}
            (ProviderTag::CommandCode, ModelTag::LingFlash) => {
                normalize_commandcode_ling_usage(&mut data)?;
            }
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
fn normalize_commandcode_deepseek_usage(data: &mut Value) -> Result<(), CreateStreamRequestError> {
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

    fn normalize(model_tag: ModelTag, usage: Value) -> Value {
        let mut adapter = ResponseAdapter::new(ProviderTag::CommandCode, model_tag);
        let chunks = adapter
            .normalize(json!({ "choices": [], "usage": usage }))
            .unwrap();
        assert_eq!(chunks.len(), 1);
        chunks.into_iter().next().unwrap()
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
