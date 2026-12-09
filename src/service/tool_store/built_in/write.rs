use std::{io::ErrorKind, path::Path, sync::Arc};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        Interaction, InteractionError, InteractionResult, PreflightError, RawToolResult,
        ToolDefinition, ToolExecOutcome, ToolExecResult, rejected_by_approval, resolve_agent_path,
        text_error, text_result,
    },
};

const APPROVAL_PREVIEW_CHARS: usize = 4000;

pub fn write() -> ToolDefinition {
    ToolDefinition {
        name: "write".to_owned(),
        description: include_str!("./write.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要写入的文件的相对路径或绝对路径"
                },
                "content": {
                    "type": "string",
                    "description": "要写入的文本内容，可以为空字符串"
                }
            },
            "required": ["path", "content"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        approval_path: Some(approval_path),
        preflight,
    }
}

struct WriteParameters {
    path: String,
    content: String,
}

fn parse_parameters(parameters: &Value) -> Result<WriteParameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "path" | "content"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }

    let path = match parameters.get("path") {
        Some(Value::String(path)) if !path.is_empty() => path.clone(),
        _ => return Err("参数 path 非法，path 必须是非空字符串".to_owned()),
    };
    let content = match parameters.get("content") {
        Some(Value::String(content)) => content.clone(),
        _ => return Err("参数 content 非法，content 必须是字符串".to_owned()),
    };
    Ok(WriteParameters { path, content })
}

/// write 根据自己的参数 schema 提取审批路径。
fn approval_path(parameters: &Value) -> Option<&Path> {
    parameters.get("path")?.as_str().map(Path::new)
}

/// write 调用需要真实用户审批；参数非法时不发起审批，直接报错
fn interact(
    _system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let parameters =
        parse_parameters(parameters).map_err(|error| InteractionError::InvalidParameter {
            name: "write".to_owned(),
            error,
        })?;
    Ok(Interaction::Approval {
        message: approval_message(&parameters),
    })
}

fn approval_message(parameters: &WriteParameters) -> String {
    format!(
        "写入文件：{}\n\n内容：\n{}",
        parameters.path,
        preview(&parameters.content)
    )
}

fn preview(text: &str) -> String {
    if text.is_empty() {
        return "（空内容）".to_owned();
    }
    let mut chars = text.chars();
    let preview: String = chars.by_ref().take(APPROVAL_PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{preview}\n……（内容过长，已截断）")
    } else {
        preview
    }
}

/// 审批被拒绝时返回被拒绝的结果，工具不会被执行
fn preflight(
    _system: System,
    _agent_id: String,
    parameters: &Value,
    interaction_result: InteractionResult,
) -> Result<Option<RawToolResult>, PreflightError> {
    let InteractionResult::Approval {
        is_approved,
        reject_reason,
    } = interaction_result
    else {
        // 合法参数只会发起审批交互，审批结果以外的交互结果说明交互与工具不匹配
        return Err(PreflightError::ResultVariantMismatch {
            name: "write".to_owned(),
        });
    };
    Ok(rejected_by_approval(
        "write",
        parameters,
        is_approved,
        reject_reason,
    ))
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(exec_async_with_agent(
        system, agent_id, parameters, cancel,
    )))
}

async fn exec_async_with_agent(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let parameters = match parse_parameters(&parameters) {
        Ok(parameters) => parameters,
        Err(error) => return text_error(error),
    };
    let path = match resolve_agent_path(&system, &agent_id, Some(Path::new(&parameters.path))).await
    {
        Ok(path) => path,
        Err(error) => return text_error(error),
    };

    let existed = match tokio::fs::metadata(&path).await {
        Ok(metadata) => {
            if metadata.is_dir() {
                return text_error(format!("路径{}是目录，无法写入文件", parameters.path));
            }
            if !metadata.is_file() {
                return text_error(format!("路径{}不是普通文件，无法写入", parameters.path));
            }
            true
        }
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => {
            return text_error(format!("读取路径{}的元数据失败：{error}", parameters.path));
        }
    };

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = tokio::fs::create_dir_all(parent).await
    {
        return text_error(format!("创建目录{}失败：{error}", parent.display()));
    }
    if cancel.is_cancelled() {
        return None;
    }

    match tokio::fs::write(&path, parameters.content.as_bytes()).await {
        Ok(()) => text_result(format!(
            "{}文件{}，共 {} 字节",
            if existed { "已覆盖" } else { "已创建" },
            parameters.path,
            parameters.content.len()
        )),
        Err(error) => text_error(format!("写入文件{}失败：{error}", parameters.path)),
    }
}

#[cfg(test)]
async fn exec_async(parameters: Value, cancel: CancellationToken) -> ToolExecResult {
    let system = System::new("sqlite::memory:").await.unwrap();
    exec_async_with_agent(system, "test-agent".to_owned(), parameters, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn system() -> System {
        System::new("sqlite::memory:").await.unwrap()
    }

    async fn execute(parameters: Value) -> Result<RawToolResult, String> {
        exec_async(parameters, CancellationToken::new())
            .await
            .expect("the tool must not be cancelled")
    }

    async fn execute_error(parameters: Value) -> String {
        match execute(parameters).await {
            Ok(_) => panic!("expected the tool to fail"),
            Err(error) => error,
        }
    }

    fn parameters(path: &Path, content: &str) -> Value {
        json!({
            "path": path.to_string_lossy(),
            "content": content
        })
    }

    #[tokio::test]
    async fn creates_missing_parent_directories_and_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/deep/sample.txt");

        let result = execute(parameters(&path, "你好\n")).await.unwrap();
        assert_eq!(
            result.text,
            format!("已创建文件{}，共 7 字节", path.to_string_lossy())
        );
        assert_eq!(tokio::fs::read_to_string(&path).await.unwrap(), "你好\n");
    }

    #[tokio::test]
    async fn overwrites_an_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "old content\n").await.unwrap();

        let result = execute(parameters(&path, "new")).await.unwrap();
        assert_eq!(
            result.text,
            format!("已覆盖文件{}，共 3 字节", path.to_string_lossy())
        );
        assert_eq!(tokio::fs::read_to_string(&path).await.unwrap(), "new");
    }

    #[tokio::test]
    async fn writes_an_empty_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("empty.txt");

        let result = execute(parameters(&path, "")).await.unwrap();
        assert_eq!(
            result.text,
            format!("已创建文件{}，共 0 字节", path.to_string_lossy())
        );
        assert_eq!(tokio::fs::read(&path).await.unwrap(), b"");
    }

    #[tokio::test]
    async fn rejects_directories_and_invalid_parameters() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            execute_error(parameters(directory.path(), "x")).await,
            format!(
                "路径{}是目录，无法写入文件",
                directory.path().to_string_lossy()
            )
        );
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "path": "", "content": "" })).await,
            "参数 path 非法，path 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({ "path": "a" })).await,
            "参数 content 非法，content 必须是字符串"
        );
        assert_eq!(
            execute_error(json!({ "path": "a", "content": "", "unknown": true })).await,
            "参数 unknown 非法，不支持该参数"
        );
    }

    #[tokio::test]
    async fn interaction_requests_approval_only_for_valid_parameters() {
        let valid = parameters(Path::new("sample.txt"), "content");
        let Interaction::Approval { message } =
            interact(system().await, "agent".to_owned(), &valid).unwrap()
        else {
            panic!("a valid write call must request approval");
        };
        assert!(message.contains("写入文件：sample.txt"));
        assert!(message.contains("内容：\ncontent"));

        let empty = parameters(Path::new("empty.txt"), "");
        let Interaction::Approval { message } =
            interact(system().await, "agent".to_owned(), &empty).unwrap()
        else {
            panic!("a valid write call must request approval");
        };
        assert!(message.contains("（空内容）"));

        assert!(matches!(
            interact(
                system().await,
                "agent".to_owned(),
                &json!({ "path": "a" })
            ),
            Err(InteractionError::InvalidParameter { name, .. }) if name == "write"
        ));
    }

    #[tokio::test]
    async fn preflight_short_circuits_only_a_rejected_approval() {
        let parameters = parameters(Path::new("sample.txt"), "content");
        let rejected = preflight(
            system().await,
            "agent".to_owned(),
            &parameters,
            InteractionResult::Approval {
                is_approved: false,
                reject_reason: "不允许写文件".to_owned(),
            },
        )
        .expect("a rejected approval must not execute the tool")
        .expect("a rejected approval must produce a tool result");
        assert_eq!(rejected.text, "（工具被拒绝：write）\n不允许写文件");

        assert!(
            preflight(
                system().await,
                "agent".to_owned(),
                &parameters,
                InteractionResult::Approval {
                    is_approved: true,
                    reject_reason: String::new(),
                },
            )
            .unwrap()
            .is_none()
        );
        assert!(matches!(
            preflight(
                system().await,
                "agent".to_owned(),
                &parameters,
                InteractionResult::None
            ),
            Err(PreflightError::ResultVariantMismatch { name }) if name == "write"
        ));
    }

    #[tokio::test]
    async fn cancellation_wins_over_writing() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            exec_async(
                json!({ "path": "sample.txt", "content": "content" }),
                cancel
            )
            .await
            .is_none()
        );
    }
}
