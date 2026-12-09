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

use super::child_agent::{is_async, spawn_and_wait, validate_common_parameters};

pub fn spawn_child_agent() -> ToolDefinition {
    ToolDefinition {
        name: "spawn_child_agent".to_owned(),
        description: include_str!("./spawn_child_agent.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "preset": {
                    "type": "string",
                    "minLength": 1,
                    "description": "用于创建子智能体的预设名称"
                },
                "name": {
                    "type": "string",
                    "minLength": 1,
                    "description": "闭邻域内唯一的子智能体名称"
                },
                "prompt": {
                    "type": "string",
                    "minLength": 1,
                    "description": "子智能体的工作目标与约束"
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
            "required": ["preset", "name", "prompt", "is_async"],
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
    let prepared = prepare(parameters);
    let (preset, name, prompt, asynchronous) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            return ToolExecOutcome::Sync(Box::pin(async move { text_error(error) }));
        }
    };
    let task: BoxFuture<'static, ToolExecResult> = Box::pin(spawn_and_wait(
        system, agent_id, preset, name, prompt, cancel,
    ));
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

fn prepare(parameters: Value) -> Result<(String, String, String, bool), String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters.keys().find(|name| {
        !matches!(
            name.as_str(),
            "preset" | "name" | "prompt" | "is_async" | "title"
        )
    }) {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }
    let preset = match parameters.get("preset") {
        Some(Value::String(preset)) if !preset.trim().is_empty() => preset.trim().to_owned(),
        _ => return Err("参数 preset 非法，preset 必须是非空字符串".to_owned()),
    };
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
    Ok((preset, name, prompt, asynchronous))
}
