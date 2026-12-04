//! 本模块只负责提供工具元数据、执行工具并提供相关的数据类型支持，异步工具的调度由 async_tool_supervisor 模块负责

mod child_agent;
mod command_child_agent;
mod list_agent_presets;
mod list_closed_neighbourhood;
mod read_local_text_file;
mod read_media;
mod shell;
mod spawn_child_agent;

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
    /// 工具成功产生的文本正文
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

pub type ToolExecResult = Option<Result<RawToolResult, String>>;

pub enum ToolExecOutcome {
    Sync(BoxFuture<'static, ToolExecResult>),
    Async {
        /// 异步工具调用必填的标题，由 ToolStore 在解析参数后统一填入。
        title: String,
        /// 立即回填给大模型的回执
        receipt: RawToolResult,
        /// tokio 任务句柄，返回 None 表示被取消，返回 Some(Err) 表示执行失败
        task: BoxFuture<'static, ToolExecResult>,
    },
}

fn text_result(text: impl Into<String>) -> ToolExecResult {
    Some(Ok(RawToolResult {
        text: text.into(),
        media_list: Vec::new(),
    }))
}

fn text_error(text: impl Into<String>) -> ToolExecResult {
    Some(Err(text.into()))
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

/// 准备一次工具执行。真正的同步或异步工作由返回的 Future 完成
/// fn(system, agent_id, parameter, cancel token)
type Exec = fn(System, String, Value, CancellationToken) -> ToolExecOutcome;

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
    /// `agent_id` 是发起工具调用的 Agent。
    /// `parameter` 是 ToolCall 的原始参数字符串。
    /// 参数错误、工具自身执行失败以及工具自身 panic 均转换为面向模型的错误结果。
    pub fn execute(
        &self,
        system: System,
        agent_id: &str,
        name: &str,
        parameter: &str,
        cancel: CancellationToken,
    ) -> Result<ToolExecOutcome, ToolStoreExecuteError> {
        let parameter = match serde_json::from_str(parameter) {
            Ok(parameter) => parameter,
            Err(error) => {
                return Ok(sync_ready(text_error(format!(
                    "工具参数非法，必须是有效的 JSON：{error}"
                ))));
            }
        };
        let tool_title = tool_title(&parameter);
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| ToolStoreExecuteError::NoSuchTool {
                name: name.to_owned(),
            })?;

        // Sync 和 Async 的执行阶段都隔离 Future panic；准备阶段 panic 直接向外传播。
        let outcome = (definition.exec)(system, agent_id.to_owned(), parameter, cancel);
        Ok(match outcome {
            ToolExecOutcome::Sync(task) => ToolExecOutcome::Sync(catch_tool_panic(task)),
            ToolExecOutcome::Async {
                mut receipt, task, ..
            } => {
                let title = tool_title
                    .filter(|title| !title.trim().is_empty())
                    .ok_or_else(|| ToolStoreExecuteError::MissingAsyncToolTitle {
                        name: name.to_owned(),
                    })?;
                receipt.text = crate::service::prompt::fill_tool_receipt();
                ToolExecOutcome::Async {
                    title,
                    receipt,
                    task: catch_tool_panic(task),
                }
            }
        })
    }

    fn shell_spec(&self, name: &str) -> Option<shell::ShellSpec> {
        self.shells.iter().find(|shell| shell.name == name).cloned()
    }
}

fn sync_ready(result: ToolExecResult) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(async move { result }))
}

fn catch_tool_panic(
    task: BoxFuture<'static, ToolExecResult>,
) -> BoxFuture<'static, ToolExecResult> {
    Box::pin(async move {
        match AssertUnwindSafe(task).catch_unwind().await {
            Ok(result) => result,
            Err(payload) => text_error(format!("发生 panic：{}", panic_payload_to_string(payload))),
        }
    })
}

/// 从已解析的参数中提取标题。正常执行只在 `execute` 中调用一次；
/// `pub(in crate::service)` 是为了让异步工具监管器在进程重启后的 recover 中恢复标题。
pub(in crate::service) fn tool_title(parameter: &Value) -> Option<String> {
    parameter
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

pub fn create_tool_store() -> ToolStore {
    // 只在 System 启动时探测 Shell，并将实际可用的类型填进工具描述。
    let shells = shell::detect_shells();
    ToolStore {
        definitions: vec![
            list_agent_presets::list_agent_presets(),
            list_closed_neighbourhood::list_closed_neighbourhood(),
            spawn_child_agent::spawn_child_agent(),
            command_child_agent::command_child_agent(),
            read_local_text_file::read_local_text_file(),
            read_media::read_media(),
            shell::shell(&shells),
        ],
        shells,
    }
}

#[derive(Error, Debug)]
pub enum ToolStoreExecuteError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
    #[error("asynchronous tool {name} did not provide a title")]
    MissingAsyncToolTitle { name: String },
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
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        panic!("sync panic")
    }

    fn future_panic(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Sync(Box::pin(async { panic!("async panic") }))
    }

    fn async_without_title(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Async {
            title: String::new(),
            receipt: RawToolResult {
                text: String::new(),
                media_list: Vec::new(),
            },
            task: Box::pin(async { None }),
        }
    }

    async fn execute_sync(
        store: &ToolStore,
        name: &str,
        parameter: &str,
    ) -> Result<RawToolResult, String> {
        let system = System::new("sqlite::memory:").await.unwrap();
        let outcome = store
            .execute(system, "agent", name, parameter, CancellationToken::new())
            .unwrap();
        let ToolExecOutcome::Sync(task) = outcome else {
            panic!("expected synchronous tool execution");
        };
        task.await.unwrap()
    }

    async fn execute_sync_error(store: &ToolStore, name: &str, parameter: &str) -> String {
        match execute_sync(store, name, parameter).await {
            Ok(_) => panic!("expected tool execution to fail"),
            Err(error) => error,
        }
    }

    #[tokio::test]
    async fn converts_tool_future_panics_to_errors() {
        let error = execute_sync_error(&store_with_exec(future_panic), "panic_tool", "{}").await;
        assert_eq!(error, "发生 panic：async panic");
    }

    #[tokio::test]
    async fn rejects_async_outcomes_without_titles() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let error = match store_with_exec(async_without_title).execute(
            system,
            "agent",
            "panic_tool",
            "{}",
            CancellationToken::new(),
        ) {
            Ok(_) => panic!("expected a missing title error"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            ToolStoreExecuteError::MissingAsyncToolTitle { name } if name == "panic_tool"
        ));
    }

    #[tokio::test]
    async fn returns_invalid_json_as_an_error_without_executing_the_tool() {
        let error =
            execute_sync_error(&store_with_exec(prepare_panic), "panic_tool", "not json").await;
        assert!(error.starts_with("工具参数非法，必须是有效的 JSON："));
    }

    #[tokio::test]
    async fn returns_tool_parameter_errors_as_errors() {
        let error = execute_sync_error(&create_tool_store(), "read_local_text_file", "null").await;
        assert_eq!(error, "参数非法，工具参数必须是 JSON 对象");
    }

    #[test]
    fn registers_agent_and_local_tools() {
        let store = create_tool_store();
        for expected in [
            "list_agent_presets",
            "list_closed_neighbourhood",
            "spawn_child_agent",
            "command_child_agent",
            "read_local_text_file",
            "read_media",
            "shell",
        ] {
            assert!(
                store
                    .definitions()
                    .iter()
                    .any(|definition| definition.name == expected),
                "missing tool {expected}"
            );
        }
    }
}
