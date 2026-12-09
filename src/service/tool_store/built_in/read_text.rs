use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use std::{path::Path, sync::Arc};

use crate::{
    System,
    service::tool_store::{
        ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction, no_preflight,
        resolve_agent_path, text_error, text_result,
    },
};

pub fn read_text() -> ToolDefinition {
    ToolDefinition {
        name: "read_text".to_string(),
        description: include_str!("./read_text.md").to_string(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要读取的本地文本文件的相对路径或绝对路径"
                },
                "start": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "起始行号（1-based，包含该行），默认为 1"
                },
                "end": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "结束行号（1-based，包含该行），默认为文件最后一行"
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact: no_interaction,
        approval_path: None,
        preflight: no_preflight,
    }
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(exec_async(system, agent_id, parameters, cancel)))
}

async fn exec_async(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let Some(parameters) = parameters.as_object() else {
        return text_error("参数非法，工具参数必须是 JSON 对象");
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "path" | "start" | "end"))
    {
        return text_error(format!("参数 {name} 非法，不支持该参数"));
    }

    let path = match parameters.get("path") {
        Some(Value::String(path)) if !path.is_empty() => path,
        _ => return text_error("参数 path 非法，path 必须是非空字符串"),
    };
    let start = match optional_line_number(parameters, "start") {
        Ok(start) => start.unwrap_or(1),
        Err(error) => return text_error(error),
    };
    let end = match optional_line_number(parameters, "end") {
        Ok(end) => end.unwrap_or(usize::MAX),
        Err(error) => return text_error(error),
    };
    if start > end {
        return text_error("参数 start 和 end 非法，start 不能大于 end");
    }
    let resolved_path = match resolve_agent_path(&system, &agent_id, Some(Path::new(path))).await {
        Ok(path) => path,
        Err(error) => return text_error(error),
    };

    let content = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::read_to_string(&resolved_path) => {
            match result {
                Ok(content) => content,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return text_error(format!("文件{path}不存在"));
                }
                Err(error) => return text_error(format!("读取文件{path}失败：{error}")),
            }
        }
    };
    if content.is_empty() {
        return text_result("空文件");
    }

    let mut output = String::new();
    for (index, line) in content.lines().enumerate().skip(start - 1) {
        // 格式化可能占用较长时间；定期检查并周期性让出，避免取消通知无法被处理。
        if cancel.is_cancelled() {
            return None;
        }
        if index % 4096 == 0 {
            tokio::task::yield_now().await;
        }
        let line_number = index + 1;
        if line_number > end {
            break;
        }
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(&format!("{line_number}: {line}"));
    }
    text_result(output)
}

/// 读取并校验可选的 1-based 行号参数
fn optional_line_number(
    parameters: &Map<String, Value>,
    name: &str,
) -> Result<Option<usize>, String> {
    let Some(value) = parameters.get(name) else {
        return Ok(None);
    };
    let Some(value) = value.as_u64().filter(|value| *value > 0) else {
        return Err(format!(
            "参数 {name} 非法，如果传入 {name} ，则 {name} 必须是自然数"
        ));
    };
    let value = usize::try_from(value)
        .map_err(|_| format!("参数 {name} 非法，如果传入 {name} ，则 {name} 必须是自然数"))?;
    Ok(Some(value))
}
