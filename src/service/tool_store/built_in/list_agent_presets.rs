use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::{
        persistence::derived::AgentPresetSanitized,
        tool_store::{
            ToolDefinition, ToolExecOutcome, no_interaction, no_preflight, text_error, text_result,
        },
    },
};

pub fn list_agent_presets() -> ToolDefinition {
    ToolDefinition {
        name: "list_agent_presets".to_owned(),
        description: include_str!("./list_agent_presets.md").to_owned(),
        parameters_schema: json!({
            "type": "object",
            "description": "参数被忽略"
        }),
        exec: Arc::new(exec),
        interact: no_interaction,
        approval_path: None,
        preflight: no_preflight,
    }
}

fn exec(
    system: System,
    _agent_id: String,
    _parameters: Value,
    _cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(async move {
        match system.list_agent_presets().await {
            Ok(presets) => text_result(format_presets(&presets)),
            Err(error) => text_error(format!("查询智能体预设失败：{error}")),
        }
    }))
}

fn format_presets(presets: &[AgentPresetSanitized]) -> String {
    if presets.is_empty() {
        return "当前没有可用的智能体预设。".to_owned();
    }
    presets
        .iter()
        .map(|preset| format!("# {}\n\n{}", preset.name, preset.description))
        .collect::<Vec<_>>()
        .join("\n\n")
}
