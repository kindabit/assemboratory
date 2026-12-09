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

const APPROVAL_PREVIEW_CHARS: usize = 2000;

pub fn replace() -> ToolDefinition {
    ToolDefinition {
        name: "replace".to_owned(),
        description: include_str!("./replace.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要替换的文件的相对路径或绝对路径"
                },
                "old_string": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要被替换的原始文本，必须与文件内容完全匹配"
                },
                "new_string": {
                    "type": "string",
                    "description": "替换后的文本，可以为空字符串"
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "是否替换所有匹配，默认为 false；为 false 时 old_string 必须只出现一次"
                }
            },
            "required": ["path", "old_string", "new_string"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        approval_path: Some(approval_path),
        preflight,
    }
}

struct ReplaceParameters {
    path: String,
    old_string: String,
    new_string: String,
    replace_all: bool,
}

fn parse_parameters(parameters: &Value) -> Result<ReplaceParameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters.keys().find(|name| {
        !matches!(
            name.as_str(),
            "path" | "old_string" | "new_string" | "replace_all"
        )
    }) {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }

    let path = match parameters.get("path") {
        Some(Value::String(path)) if !path.is_empty() => path.clone(),
        _ => return Err("参数 path 非法，path 必须是非空字符串".to_owned()),
    };
    let old_string = match parameters.get("old_string") {
        Some(Value::String(old_string)) if !old_string.is_empty() => old_string.clone(),
        Some(Value::String(_)) => {
            return Err(
                "参数 old_string 非法，old_string 不能为空；创建或覆盖文件请使用 write 工具"
                    .to_owned(),
            );
        }
        _ => return Err("参数 old_string 非法，old_string 必须是不为空的字符串".to_owned()),
    };
    let new_string = match parameters.get("new_string") {
        Some(Value::String(new_string)) => new_string.clone(),
        _ => return Err("参数 new_string 非法，new_string 必须是字符串".to_owned()),
    };
    let replace_all = match parameters.get("replace_all") {
        None => false,
        Some(Value::Bool(replace_all)) => *replace_all,
        Some(_) => return Err("参数 replace_all 非法，replace_all 必须是布尔值".to_owned()),
    };
    if old_string == new_string {
        return Err("参数 old_string 与 new_string 相同，没有需要修改的内容".to_owned());
    }
    Ok(ReplaceParameters {
        path,
        old_string,
        new_string,
        replace_all,
    })
}

/// replace 根据自己的参数 schema 提取审批路径。
fn approval_path(parameters: &Value) -> Option<&Path> {
    parameters.get("path")?.as_str().map(Path::new)
}

/// replace 调用需要真实用户审批；参数非法时不发起审批，直接报错
fn interact(
    _system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let parameters =
        parse_parameters(parameters).map_err(|error| InteractionError::InvalidParameter {
            name: "replace".to_owned(),
            error,
        })?;
    Ok(Interaction::Approval {
        message: approval_message(&parameters),
    })
}

fn approval_message(parameters: &ReplaceParameters) -> String {
    format!(
        "替换文件：{}\n替换所有匹配：{}\n\n原文本：\n{}\n\n新文本：\n{}",
        parameters.path,
        if parameters.replace_all { "是" } else { "否" },
        preview(&parameters.old_string),
        preview(&parameters.new_string),
    )
}

fn preview(text: &str) -> String {
    if text.is_empty() {
        return "（空）".to_owned();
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
            name: "replace".to_owned(),
        });
    };
    Ok(rejected_by_approval(
        "replace",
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

    let metadata = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::metadata(&path) => match result {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return text_error(format!("文件{}不存在", parameters.path));
            }
            Err(error) => {
                return text_error(format!("读取文件{}的元数据失败：{error}", parameters.path));
            }
        }
    };
    if metadata.is_dir() {
        return text_error(format!("路径{}是目录，不是文件", parameters.path));
    }
    if !metadata.is_file() {
        return text_error(format!("路径{}不是普通文件，无法替换", parameters.path));
    }

    let content = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::read_to_string(&path) => match result {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                return text_error(format!(
                    "文件{}不是有效的 UTF-8 文本，无法替换",
                    parameters.path
                ));
            }
            Err(error) => return text_error(format!("读取文件{}失败：{error}", parameters.path)),
        }
    };
    if cancel.is_cancelled() {
        return None;
    }

    // BOM 不参与匹配，写回时再补上；换行符按文件自己的风格适配。
    let (has_bom, content) = match content.strip_prefix('\u{feff}') {
        Some(content) => (true, content.to_owned()),
        None => (false, content),
    };
    let crlf = content.contains("\r\n");
    let old_string = to_file_line_endings(&parameters.old_string, crlf);
    let new_string = to_file_line_endings(&parameters.new_string, crlf);
    let occurrences = content.matches(&old_string).count();
    if occurrences == 0 {
        return text_error(format!(
            "没有在文件{}中找到 old_string，它必须与文件内容完全匹配（包括空白和缩进）",
            parameters.path
        ));
    }
    if occurrences > 1 && !parameters.replace_all {
        return text_error(format!(
            "old_string 在文件{}中出现了 {occurrences} 次，请提供更多上下文使其唯一，或者把 replace_all 设为 true",
            parameters.path
        ));
    }

    let replacements = if parameters.replace_all {
        occurrences
    } else {
        1
    };
    let replaced = if parameters.replace_all {
        content.replace(&old_string, &new_string)
    } else {
        content.replacen(&old_string, &new_string, 1)
    };
    if replaced == content {
        return text_error(format!("替换后文件{}的内容没有变化", parameters.path));
    }
    if cancel.is_cancelled() {
        return None;
    }

    let mut output = String::with_capacity(replaced.len() + usize::from(has_bom) * 3);
    if has_bom {
        output.push('\u{feff}');
    }
    output.push_str(&replaced);
    if let Err(error) = tokio::fs::write(&path, output.as_bytes()).await {
        return text_error(format!("写入文件{}失败：{error}", parameters.path));
    }
    text_result(format!(
        "已替换文件{}，共替换 {replacements} 处",
        parameters.path
    ))
}

/// 把文本统一为文件使用的换行符，使 LF 和 CRLF 之间不会互相导致匹配失败
fn to_file_line_endings(text: &str, crlf: bool) -> String {
    let normalized = text.replace("\r\n", "\n");
    if crlf {
        normalized.replace('\n', "\r\n")
    } else {
        normalized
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

    fn parameters(path: &Path, old_string: &str, new_string: &str) -> Value {
        json!({
            "path": path.to_string_lossy(),
            "old_string": old_string,
            "new_string": new_string
        })
    }

    #[tokio::test]
    async fn replaces_a_unique_match() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "first\nsecond\nthird\n")
            .await
            .unwrap();

        let result = execute(parameters(&path, "second", "changed"))
            .await
            .unwrap();
        assert_eq!(
            result.text,
            format!("已替换文件{}，共替换 1 处", path.to_string_lossy())
        );
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "first\nchanged\nthird\n"
        );
    }

    #[tokio::test]
    async fn replaces_all_matches_when_requested() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "old old old\n").await.unwrap();

        let mut parameters = parameters(&path, "old", "new");
        parameters["replace_all"] = Value::Bool(true);
        let result = execute(parameters).await.unwrap();
        assert_eq!(
            result.text,
            format!("已替换文件{}，共替换 3 处", path.to_string_lossy())
        );
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "new new new\n"
        );
    }

    #[tokio::test]
    async fn rejects_multiple_matches_without_replace_all_and_keeps_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "same\nsame\n").await.unwrap();

        let error = execute_error(parameters(&path, "same", "different")).await;
        assert!(error.contains("出现了 2 次"), "{error}");
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "same\nsame\n"
        );
    }

    #[tokio::test]
    async fn rejects_missing_matches_and_keeps_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "content\n").await.unwrap();

        let error = execute_error(parameters(&path, "missing", "new")).await;
        assert!(error.contains("没有在文件"), "{error}");
        assert_eq!(tokio::fs::read_to_string(&path).await.unwrap(), "content\n");
    }

    #[tokio::test]
    async fn preserves_crlf_line_endings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "first\r\nsecond\r\nthird\r\n")
            .await
            .unwrap();

        let result = execute(parameters(&path, "first\nsecond", "first\nchanged"))
            .await
            .unwrap();
        assert_eq!(
            result.text,
            format!("已替换文件{}，共替换 1 处", path.to_string_lossy())
        );
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "first\r\nchanged\r\nthird\r\n"
        );
    }

    #[tokio::test]
    async fn preserves_a_bom() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "\u{feff}first\nsecond\n")
            .await
            .unwrap();

        execute(parameters(&path, "second", "changed"))
            .await
            .unwrap();
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "\u{feff}first\nchanged\n"
        );
    }

    #[tokio::test]
    async fn allows_deleting_text_with_an_empty_new_string() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "keep\ndelete me\nkeep\n")
            .await
            .unwrap();

        execute(parameters(&path, "delete me\n", "")).await.unwrap();
        assert_eq!(
            tokio::fs::read_to_string(&path).await.unwrap(),
            "keep\nkeep\n"
        );
    }

    #[tokio::test]
    async fn rejects_invalid_parameters() {
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "path": "a", "old_string": "", "new_string": "b" })).await,
            "参数 old_string 非法，old_string 不能为空；创建或覆盖文件请使用 write 工具"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "old_string": "same",
                "new_string": "same"
            }))
            .await,
            "参数 old_string 与 new_string 相同，没有需要修改的内容"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "old_string": "a",
                "new_string": "b",
                "replace_all": "yes"
            }))
            .await,
            "参数 replace_all 非法，replace_all 必须是布尔值"
        );
        assert_eq!(
            execute_error(json!({
                "path": "a",
                "old_string": "a",
                "new_string": "b",
                "unknown": true
            }))
            .await,
            "参数 unknown 非法，不支持该参数"
        );

        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.txt");
        assert_eq!(
            execute_error(parameters(&missing, "a", "b")).await,
            format!("文件{}不存在", missing.to_string_lossy())
        );
        let category = directory.path().join("category");
        tokio::fs::create_dir(&category).await.unwrap();
        assert_eq!(
            execute_error(parameters(&category, "a", "b")).await,
            format!("路径{}是目录，不是文件", category.to_string_lossy())
        );
    }

    #[tokio::test]
    async fn interaction_requests_approval_only_for_valid_parameters() {
        let path = Path::new("sample.txt");
        let valid = parameters(path, "a", "b");
        let Interaction::Approval { message } =
            interact(system().await, "agent".to_owned(), &valid).unwrap()
        else {
            panic!("a valid replace call must request approval");
        };
        assert!(message.contains("替换文件：sample.txt"));
        assert!(message.contains("替换所有匹配：否"));
        assert!(message.contains("原文本：\na"));
        assert!(message.contains("新文本：\nb"));

        let mut replace_all = parameters(path, "a", "b");
        replace_all["replace_all"] = Value::Bool(true);
        let Interaction::Approval { message } =
            interact(system().await, "agent".to_owned(), &replace_all).unwrap()
        else {
            panic!("a valid replace call must request approval");
        };
        assert!(message.contains("替换所有匹配：是"));

        assert!(matches!(
            interact(
                system().await,
                "agent".to_owned(),
                &json!({ "path": "a", "old_string": "", "new_string": "b" })
            ),
            Err(InteractionError::InvalidParameter { name, .. }) if name == "replace"
        ));
    }

    #[tokio::test]
    async fn preflight_short_circuits_only_a_rejected_approval() {
        let parameters = parameters(Path::new("sample.txt"), "a", "b");
        let rejected = preflight(
            system().await,
            "agent".to_owned(),
            &parameters,
            InteractionResult::Approval {
                is_approved: false,
                reject_reason: "太危险".to_owned(),
            },
        )
        .expect("a rejected approval must not execute the tool")
        .expect("a rejected approval must produce a tool result");
        assert_eq!(rejected.text, "（工具被拒绝：replace）\n太危险");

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
            Err(PreflightError::ResultVariantMismatch { name }) if name == "replace"
        ));
    }

    #[tokio::test]
    async fn cancellation_wins_over_replacing() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            exec_async(
                json!({
                    "path": "sample.txt",
                    "old_string": "a",
                    "new_string": "b"
                }),
                cancel
            )
            .await
            .is_none()
        );
    }

    #[test]
    fn line_endings_are_adapted_to_the_file() {
        assert_eq!(to_file_line_endings("a\nb", false), "a\nb");
        assert_eq!(to_file_line_endings("a\r\nb", false), "a\nb");
        assert_eq!(to_file_line_endings("a\nb", true), "a\r\nb");
        assert_eq!(to_file_line_endings("a\r\nb", true), "a\r\nb");
    }
}
