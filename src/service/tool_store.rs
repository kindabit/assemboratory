//! 本模块只负责提供工具元数据、执行工具并提供相关的数据类型支持，异步工具的调度由 async_tool_supervisor 模块负责

mod read_local_text_file;
mod shell;

use std::panic::AssertUnwindSafe;

use futures_util::{FutureExt, future::BoxFuture};
use serde_json::Value;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::{System, types::AbstractMedia};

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

pub enum ToolExecOutcome {
    Sync(BoxFuture<'static, Option<RawToolResult>>),
    Async {
        /// 立即回填给大模型的回执
        receipt: RawToolResult,
        /// tokio 任务句柄，返回 None 表示被取消
        task: BoxFuture<'static, Option<RawToolResult>>,
    },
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

/// 准备一次工具执行。真正的同步或异步工作由返回的 Future 完成。
type Exec = fn(System, Value, CancellationToken) -> ToolExecOutcome;

pub struct ToolStore {
    definitions: Vec<ToolDefinition>,
    shells: Vec<shell::ShellSpec>,
}

impl ToolStore {
    pub fn definitions(&self) -> &[ToolDefinition] {
        &self.definitions
    }

    /// 准备指定名称的工具调用，由 Agent Actor 决定如何驱动返回的执行方式。
    ///
    /// `system` 让工具具有对系统自身的控制能力，工具在执行过程中只能调用 System 的公开接口
    /// `parameter` 是 ToolCall 的原始参数字符串。
    /// 参数错误、工具自身执行失败以及工具自身 panic 均转换为 RawToolResult 返回给模型。
    pub fn execute(
        &self,
        system: System,
        name: &str,
        parameter: &str,
        cancel: CancellationToken,
    ) -> Result<ToolExecOutcome, ToolStoreExecuteError> {
        let parameter = match serde_json::from_str(parameter) {
            Ok(parameter) => parameter,
            Err(error) => {
                return Ok(sync_ready(text_result(format!(
                    "工具参数非法，必须是有效的 JSON：{error}"
                ))));
            }
        };
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| ToolStoreExecuteError::NoSuchTool {
                name: name.to_owned(),
            })?;

        // Sync 和 Async 的执行阶段都隔离 Future panic；准备阶段 panic 直接向外传播。
        let outcome = (definition.exec)(system, parameter, cancel);
        Ok(match outcome {
            ToolExecOutcome::Sync(task) => ToolExecOutcome::Sync(catch_tool_panic(task)),
            ToolExecOutcome::Async { receipt, task } => ToolExecOutcome::Async {
                receipt,
                task: catch_tool_panic(task),
            },
        })
    }

    fn shell_spec(&self, name: &str) -> Option<shell::ShellSpec> {
        self.shells.iter().find(|shell| shell.name == name).cloned()
    }
}

fn sync_ready(result: Option<RawToolResult>) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(async move { result }))
}

fn catch_tool_panic(
    task: BoxFuture<'static, Option<RawToolResult>>,
) -> BoxFuture<'static, Option<RawToolResult>> {
    Box::pin(async move {
        match AssertUnwindSafe(task).catch_unwind().await {
            Ok(result) => result,
            Err(payload) => text_result(format!(
                "工具执行失败，发生 panic：{}",
                panic_payload_to_string(payload)
            )),
        }
    })
}

pub fn create_tool_store() -> ToolStore {
    // 只在 System 启动时探测 Shell，并将实际可用的类型填进工具描述。
    let shells = shell::detect_shells();
    ToolStore {
        definitions: vec![
            read_local_text_file::read_local_text_file(),
            shell::shell(&shells),
        ],
        shells,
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
            shells: Vec::new(),
        }
    }

    fn prepare_panic(
        _system: System,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        panic!("sync panic")
    }

    fn future_panic(
        _system: System,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Sync(Box::pin(async { panic!("async panic") }))
    }

    async fn execute_sync(store: &ToolStore, name: &str, parameter: &str) -> RawToolResult {
        let system = System::new("sqlite::memory:").await.unwrap();
        let outcome = store
            .execute(system, name, parameter, CancellationToken::new())
            .unwrap();
        let ToolExecOutcome::Sync(task) = outcome else {
            panic!("expected synchronous tool execution");
        };
        task.await.unwrap()
    }

    #[tokio::test]
    async fn converts_tool_future_panics_to_results() {
        let result = execute_sync(&store_with_exec(future_panic), "panic_tool", "{}").await;
        assert_eq!(result.text, "工具执行失败，发生 panic：async panic");
        assert!(result.media_list.is_empty());
    }

    #[tokio::test]
    async fn returns_invalid_json_as_a_result_without_executing_the_tool() {
        let result = execute_sync(&store_with_exec(prepare_panic), "panic_tool", "not json").await;
        assert!(result.text.starts_with("工具参数非法，必须是有效的 JSON："));
        assert!(result.media_list.is_empty());
    }

    #[tokio::test]
    async fn returns_tool_parameter_errors_as_results() {
        let result = execute_sync(&create_tool_store(), "read_local_text_file", "null").await;
        assert_eq!(result.text, "参数非法，工具参数必须是 JSON 对象");
        assert!(result.media_list.is_empty());
    }
}
