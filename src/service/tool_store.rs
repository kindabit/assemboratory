mod read_local_text_file;

use std::panic::AssertUnwindSafe;

use futures_util::{FutureExt, future::BoxFuture};
use serde_json::Value;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::types::AbstractMedia;

pub struct ToolDefinition {
    pub name: String,
    pub description: String,

    // 描述工具参数的 json schema
    pub parameters_schema: Value,
    pub exec: Exec,
}

pub struct RawToolResult {
    /// 工具产生的文本，既可能是正常结果，也可能是面向模型的错误说明
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

fn text_result(text: impl Into<String>) -> Option<RawToolResult> {
    Some(RawToolResult {
        text: text.into(),
        media_list: Vec::new(),
    })
}

fn panic_payload_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

/// 工具执行函数，返回 None 表示被取消
type Exec = fn(Value, CancellationToken) -> BoxFuture<'static, Option<RawToolResult>>;

pub struct ToolStore {
    definitions: Vec<ToolDefinition>,
}

impl ToolStore {
    pub fn definitions(&self) -> &[ToolDefinition] {
        &self.definitions
    }

    /// 使用指定参数执行指定名称的工具
    ///
    /// `parameter` 是 ToolCall 的原始参数字符串。
    /// 参数错误、工具自身执行失败以及工具自身 panic 均转换为 RawToolResult 返回给模型
    pub async fn execute(
        &self,
        name: &str,
        parameter: &str,
        cancel: CancellationToken,
    ) -> Result<Option<RawToolResult>, ToolStoreExecuteError> {
        let parameter = match serde_json::from_str(parameter) {
            Ok(parameter) => parameter,
            Err(error) => {
                return Ok(text_result(format!(
                    "工具参数非法，必须是有效的 JSON：{error}"
                )));
            }
        };
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| ToolStoreExecuteError::NoSuchTool {
                name: name.to_owned(),
            })?;
        // 将函数调用本身也放入 Future，确保同步 panic 和轮询 Future 时的 panic 都被隔离。
        let result = AssertUnwindSafe(async move { (definition.exec)(parameter, cancel).await })
            .catch_unwind()
            .await;
        match result {
            Ok(result) => Ok(result),
            Err(payload) => Ok(text_result(format!(
                "工具执行失败，发生 panic：{}",
                panic_payload_to_string(payload)
            ))),
        }
    }
}

pub fn create_tool_store() -> ToolStore {
    ToolStore {
        definitions: vec![read_local_text_file::read_local_text_file()],
    }
}

#[derive(Error, Debug)]
pub enum ToolStoreExecuteError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with_exec(exec: Exec) -> ToolStore {
        ToolStore {
            definitions: vec![ToolDefinition {
                name: "panic_tool".to_owned(),
                description: String::new(),
                parameters_schema: Value::Null,
                exec,
            }],
        }
    }

    fn sync_panic(
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> BoxFuture<'static, Option<RawToolResult>> {
        panic!("sync panic")
    }

    fn async_panic(
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> BoxFuture<'static, Option<RawToolResult>> {
        Box::pin(async { panic!("async panic") })
    }

    #[tokio::test]
    async fn converts_sync_and_async_tool_panics_to_results() {
        let cases: [(Exec, &str); 2] = [
            (sync_panic, "工具执行失败，发生 panic：sync panic"),
            (async_panic, "工具执行失败，发生 panic：async panic"),
        ];
        for (exec, expected_text) in cases {
            let result = store_with_exec(exec)
                .execute("panic_tool", "{}", CancellationToken::new())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(result.text, expected_text);
            assert!(result.media_list.is_empty());
        }
    }

    #[tokio::test]
    async fn returns_invalid_json_as_a_result_without_executing_the_tool() {
        let result = store_with_exec(sync_panic)
            .execute("panic_tool", "not json", CancellationToken::new())
            .await
            .unwrap()
            .unwrap();
        assert!(result.text.starts_with("工具参数非法，必须是有效的 JSON："));
        assert!(result.media_list.is_empty());
    }

    #[tokio::test]
    async fn returns_tool_parameter_errors_as_results() {
        let result = create_tool_store()
            .execute("read_local_text_file", "null", CancellationToken::new())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.text, "参数非法，工具参数必须是 JSON 对象");
        assert!(result.media_list.is_empty());
    }
}
