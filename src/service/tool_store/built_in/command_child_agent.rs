use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        RawToolResult, ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction,
        no_preflight, text_error,
    },
};

use super::child_agent::{deliver_and_wait, is_async, validate_common_parameters};

pub fn command_child_agent() -> ToolDefinition {
    ToolDefinition {
        name: "command_child_agent".to_owned(),
        description: include_str!("./command_child_agent.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "minLength": 1,
                    "description": "直接子智能体的名称"
                },
                "prompt": {
                    "type": "string",
                    "minLength": 1,
                    "description": "子智能体的新工作目标与约束"
                },
                "is_async": {
                    "type": "boolean",
                    "description": "是否异步等待子智能体最终输出"
                },
                "title": {
                    "type": "string",
                    "minLength": 1,
                    "description": "异步调用标题；is_async 为 true 时必填"
                }
            },
            "required": ["name", "prompt", "is_async"],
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
    let (name, prompt, asynchronous) = match prepare(parameters) {
        Ok(prepared) => prepared,
        Err(error) => {
            return ToolExecOutcome::Sync(Box::pin(async move { text_error(error) }));
        }
    };
    let task: BoxFuture<'static, ToolExecResult> =
        Box::pin(command_and_wait(system, agent_id, name, prompt, cancel));
    if asynchronous {
        ToolExecOutcome::Async {
            title: String::new(),
            receipt: RawToolResult {
                text: String::new(),
                media_list: Vec::new(),
            },
            task,
        }
    } else {
        ToolExecOutcome::Sync(task)
    }
}

fn prepare(parameters: Value) -> Result<(String, String, bool), String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "name" | "prompt" | "is_async" | "title"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }
    let name = match parameters.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() && !name.contains(['\r', '\n']) => {
            name.trim().to_owned()
        }
        _ => {
            return Err("参数 name 非法，name 必须是不含换行的非空字符串".to_owned());
        }
    };
    let asynchronous = is_async(parameters)?;
    let prompt = validate_common_parameters(parameters, asynchronous)?;
    Ok((name, prompt, asynchronous))
}

async fn command_and_wait(
    system: System,
    parent_agent_id: String,
    name: String,
    prompt: String,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let neighbourhood = match system.list_closed_neighbourhood(&parent_agent_id).await {
        Ok(neighbourhood) => neighbourhood,
        Err(error) => return text_error(format!("查询子智能体失败：{error}")),
    };
    let child = match neighbourhood
        .children
        .into_iter()
        .find(|child| child.name == name)
    {
        Some(child) => child,
        None => return text_error(format!("不存在名为 {name} 的直接子智能体")),
    };
    if child.archived {
        return text_error(format!("子智能体 {name} 已归档，不能接收命令"));
    }
    if cancel.is_cancelled() {
        return None;
    }
    deliver_and_wait(system, parent_agent_id, child.id, prompt, cancel).await
}
