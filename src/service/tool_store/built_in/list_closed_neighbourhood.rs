use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::{
        persistence::derived::AgentSanitized,
        tool_store::{
            ToolDefinition, ToolExecOutcome, no_interaction, no_preflight, text_error, text_result,
        },
    },
    types::ClosedNeighbourhood,
};

pub fn list_closed_neighbourhood() -> ToolDefinition {
    ToolDefinition {
        name: "list_closed_neighbourhood".to_owned(),
        description: include_str!("./list_closed_neighbourhood.md").to_owned(),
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
    agent_id: String,
    _parameters: Value,
    _cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(async move {
        match system.list_closed_neighbourhood(&agent_id).await {
            Ok(neighbourhood) => text_result(format_neighbourhood(&neighbourhood)),
            Err(error) => text_error(format!("查询闭邻域智能体失败：{error}")),
        }
    }))
}

fn format_neighbourhood(neighbourhood: &ClosedNeighbourhood) -> String {
    let mut sections = Vec::new();
    if let Some(parent) = &neighbourhood.parent {
        sections.push(format!("# 直接上级智能体\n\n{}", parent.name));
    }
    sections.push(format!("# 你自己\n\n{}", neighbourhood.agent.name));
    if !neighbourhood.siblings.is_empty() {
        sections.push(format!(
            "# 所有和你平级的智能体\n\n{}",
            format_names(&neighbourhood.siblings)
        ));
    }
    if !neighbourhood.children.is_empty() {
        sections.push(format!(
            "# 你拥有的所有直接下级智能体\n\n{}",
            format_names(&neighbourhood.children)
        ));
    }
    sections.join("\n\n")
}

fn format_names(agents: &[AgentSanitized]) -> String {
    agents
        .iter()
        .map(|agent| format!("- {}", agent.name))
        .collect::<Vec<_>>()
        .join("\n")
}
