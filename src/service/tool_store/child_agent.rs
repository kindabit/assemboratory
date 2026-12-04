use serde_json::{Map, Value};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::{
        agent_actor::AgentActorState,
        agent_event_hub::AgentEvent,
        persistence::derived::AgentSanitized,
        server_event_hub::ServerEvent,
        tool_store::{ToolExecResult, text_error, text_result},
    },
    types::AbstractMessageType,
};

pub(super) fn validate_common_parameters(
    parameters: &Map<String, Value>,
    is_async: bool,
) -> Result<String, String> {
    let prompt = match parameters.get("prompt") {
        Some(Value::String(prompt)) if !prompt.trim().is_empty() => prompt.clone(),
        _ => return Err("参数 prompt 非法，prompt 必须是非空字符串".to_owned()),
    };
    match parameters.get("title") {
        Some(Value::String(title)) if !title.trim().is_empty() && !title.contains(['\r', '\n']) => {
        }
        None if !is_async => {}
        Some(_) => {
            return Err(
                "参数 title 非法，title 必须是不含换行的非空字符串；异步调用必须提供 title"
                    .to_owned(),
            );
        }
        None => return Err("参数 title 非法，异步调用必须提供 title".to_owned()),
    }
    Ok(prompt)
}

pub(super) fn is_async(parameters: &Map<String, Value>) -> Result<bool, String> {
    match parameters.get("is_async") {
        Some(Value::Bool(is_async)) => Ok(*is_async),
        _ => Err("参数 is_async 非法，is_async 必须是布尔值".to_owned()),
    }
}

pub(super) async fn spawn_and_wait(
    system: System,
    parent_agent_id: String,
    preset: String,
    name: String,
    prompt: String,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    // 创建与初始消息投递不在中途响应取消，避免产生不明确的半截副作用。
    let child = match system
        .create_child_agent(&parent_agent_id, &name, &preset)
        .await
    {
        Ok(child) => child,
        Err(error) => return text_error(format!("创建子智能体失败：{error}")),
    };
    deliver_and_wait(system, parent_agent_id, child.id, prompt, cancel).await
}

pub(super) async fn deliver_and_wait(
    system: System,
    parent_agent_id: String,
    child_agent_id: String,
    prompt: String,
    cancel: CancellationToken,
) -> ToolExecResult {
    // 必须先订阅再投递，保证 FinalOutput 不会落在订阅空窗中。
    let agent_events = match system.listen_agent_event(&child_agent_id).await {
        Ok(events) => events,
        Err(error) => return text_error(format!("订阅子智能体事件失败：{error}")),
    };
    let server_events = system.listen_server_event().await;
    let command_inbox_id = match system
        .message_child_agent(&parent_agent_id, &child_agent_id, &prompt)
        .await
    {
        Ok(inbox_id) => inbox_id,
        Err(error) => return text_error(format!("向子智能体投递提示词失败：{error}")),
    };

    let waiting = wait_for_final_output(
        &system,
        &child_agent_id,
        command_inbox_id,
        agent_events,
        server_events,
    );
    tokio::pin!(waiting);
    tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        result = &mut waiting => match result {
            Ok(output) => text_result(output),
            Err(error) => text_error(error),
        },
    }
}

async fn wait_for_final_output(
    system: &System,
    child_agent_id: &str,
    command_inbox_id: i64,
    mut agent_events: tokio::sync::broadcast::Receiver<AgentEvent>,
    mut server_events: tokio::sync::broadcast::Receiver<ServerEvent>,
) -> Result<String, String> {
    let mut command_observed = false;
    let mut latest_output = None;
    loop {
        tokio::select! {
            event = agent_events.recv() => {
                match event {
                    Ok(AgentEvent::NewInbox { inbox }) if inbox.id == command_inbox_id => {
                        command_observed = true;
                        latest_output = None;
                    }
                    Ok(AgentEvent::MessageAppended { message })
                        if command_observed && message.message_type == AbstractMessageType::Output =>
                    {
                        latest_output = message.text;
                    }
                    Ok(AgentEvent::FinalOutput) if command_observed => {
                        return load_final_output(system, child_agent_id, latest_output).await;
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        // 命令在订阅开始后已经落库；事件溢出后改用当前数据库状态恢复进度。
                        command_observed = true;
                        if let Some(output) = inspect_child(system, child_agent_id, &latest_output).await? {
                            return Ok(output);
                        }
                    }
                    Err(RecvError::Closed) => {
                        return Err("子智能体事件流已关闭，无法获取最终输出".to_owned());
                    }
                }
            }
            event = server_events.recv() => {
                match event {
                    Ok(ServerEvent::AgentUpdate { agent }) if agent.id == child_agent_id => {
                        // 事件负载可能属于上一轮；只有当前数据库状态才能决定本轮是否结束。
                        if command_observed && !agent.actor_running {
                            if let Some(output) = inspect_child(system, child_agent_id, &latest_output).await? {
                                return Ok(output);
                            }
                        }
                    }
                    Ok(ServerEvent::AgentDelete { agent_id }) if agent_id == child_agent_id => {
                        return Err("子智能体在产生最终输出前被删除".to_owned());
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        if command_observed {
                            if let Some(output) = inspect_child(system, child_agent_id, &latest_output).await? {
                                return Ok(output);
                            }
                        }
                    }
                    Err(RecvError::Closed) => {
                        return Err("服务器事件流已关闭，无法获取子智能体最终输出".to_owned());
                    }
                }
            }
        }
    }
}

fn reached_final_output(agent: &AgentSanitized) -> Result<bool, String> {
    if agent.actor_running || agent.actor_state != AgentActorState::NoActor {
        return Ok(false);
    }
    if let Some(error) = &agent.error {
        return Err(format!("子智能体执行失败：{error}"));
    }
    Ok(true)
}

async fn inspect_child(
    system: &System,
    child_agent_id: &str,
    latest_output: &Option<String>,
) -> Result<Option<String>, String> {
    let agents = system
        .list_agents()
        .await
        .map_err(|error| format!("查询子智能体状态失败：{error}"))?;
    let agent = agents
        .iter()
        .find(|agent| agent.id == child_agent_id)
        .ok_or_else(|| "子智能体在产生最终输出前被删除".to_owned())?;
    if reached_final_output(agent)? {
        return load_final_output(system, child_agent_id, latest_output.clone())
            .await
            .map(Some);
    }
    Ok(None)
}

async fn load_final_output(
    system: &System,
    child_agent_id: &str,
    latest_output: Option<String>,
) -> Result<String, String> {
    if let Some(output) = latest_output {
        return Ok(output);
    }
    let snapshot = system
        .get_agent_snapshot(child_agent_id)
        .await
        .map_err(|error| format!("读取子智能体最终输出失败：{error}"))?;
    snapshot
        .message
        .iter()
        .rev()
        .find(|message| message.message_type == AbstractMessageType::Output)
        .and_then(|message| message.text.clone())
        .ok_or_else(|| "子智能体已结束，但最终输出为空".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::agent_event_hub::{InboxVO, MessageVO};

    #[tokio::test]
    async fn waits_for_the_persisted_output_and_final_marker() {
        let system = System::new("sqlite::memory:").await.unwrap();
        system
            .agent_event_hub()
            .create_topic("child")
            .await
            .unwrap();
        let agent_events = system.listen_agent_event("child").await.unwrap();
        let server_events = system.listen_server_event().await;
        // 上一轮恰好收尾时，旧 FinalOutput 可能先于本次 NewInbox 到达，必须忽略。
        system
            .agent_event_hub()
            .publish("child", AgentEvent::FinalOutput)
            .await
            .unwrap();
        system
            .agent_event_hub()
            .publish(
                "child",
                AgentEvent::NewInbox {
                    inbox: InboxVO {
                        id: 42,
                        agent_id: "child".to_owned(),
                        cut_in: false,
                        message_type: AbstractMessageType::User,
                        text: Some("new command".to_owned()),
                        async_tool_execution_id: None,
                        created_at: 0,
                        medias: Vec::new(),
                    },
                },
            )
            .await
            .unwrap();
        system
            .agent_event_hub()
            .publish(
                "child",
                AgentEvent::MessageAppended {
                    message: MessageVO {
                        id: 1,
                        agent_id: "child".to_owned(),
                        message_type: AbstractMessageType::Output,
                        text: Some("persisted answer".to_owned()),
                        tool_call_id: None,
                        tool_name: None,
                        tool_arguments: None,
                        async_tool_execution_id: None,
                        created_at: 0,
                        medias: Vec::new(),
                    },
                },
            )
            .await
            .unwrap();
        system
            .agent_event_hub()
            .publish("child", AgentEvent::FinalOutput)
            .await
            .unwrap();

        let output = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            wait_for_final_output(&system, "child", 42, agent_events, server_events),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(output, "persisted answer");
    }

    #[test]
    fn common_parameters_require_a_single_line_title_for_async_calls() {
        let parameters = serde_json::json!({"prompt": "work"});
        let parameters = parameters.as_object().unwrap();
        assert!(validate_common_parameters(parameters, false).is_ok());
        assert!(validate_common_parameters(parameters, true).is_err());

        let parameters = serde_json::json!({"prompt": "work", "title": "bad\ntitle"});
        assert!(validate_common_parameters(parameters.as_object().unwrap(), true).is_err());
        let parameters = serde_json::json!({"prompt": "work", "title": "build"});
        assert!(validate_common_parameters(parameters.as_object().unwrap(), true).is_ok());
    }
}
