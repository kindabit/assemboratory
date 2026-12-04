use std::future::Future;

use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter,
};
use tokio_util::sync::CancellationToken;

use crate::{
    service::{
        agent_command_hub::AgentCommandQueue,
        agent_event_hub::AgentEvent,
        persistence::entity,
        prompt,
        tool_store::{RawToolResult, ToolExecOutcome, ToolExecResult, ToolStoreExecuteError},
    },
    system::{System, SystemLockRequest},
    types::AbstractMessageType,
};

use super::{
    command::{OperationCommandAction, apply_operation_command, receive_latest_command},
    error::{ActorFatalError, flatten_transaction},
    message::{message_to_vo, message_type, required_field},
    state::{AgentActorState, set_actor_state},
};

/// 找到当前尾部 ToolCall 批次中下一条尚未得到结果的调用。
///
/// 结果必须按 ToolCall 的持久化顺序构成前缀，同时用 tool_call_id 校验配对。
pub(super) fn next_tool_call(
    messages: &[entity::agent_message::Model],
) -> Result<Option<entity::agent_message::Model>, String> {
    let end = messages
        .iter()
        .rposition(|message| message_type(message) != Some(AbstractMessageType::System))
        .map(|index| index + 1)
        .ok_or_else(|| "invalid message history: no non-system message".to_owned())?;

    let mut results_start = end;
    while results_start > 0
        && message_type(&messages[results_start - 1]) == Some(AbstractMessageType::ToolResult)
    {
        results_start -= 1;
    }
    let mut calls_start = results_start;
    while calls_start > 0
        && message_type(&messages[calls_start - 1]) == Some(AbstractMessageType::ToolCall)
    {
        calls_start -= 1;
    }
    if calls_start == results_start {
        return Err("invalid message history: ToolResult has no preceding ToolCall".to_owned());
    }

    let calls = &messages[calls_start..results_start];
    let results = &messages[results_start..end];
    if results.len() > calls.len() {
        return Err("invalid message history: more ToolResults than ToolCalls".to_owned());
    }

    let mut ids = std::collections::HashSet::new();
    for call in calls {
        let id = call
            .tool_call_id
            .as_deref()
            .ok_or_else(|| format!("invalid message history: ToolCall {} has no ID", call.id))?;
        if id.is_empty() || !ids.insert(id) {
            return Err(format!(
                "invalid message history: empty or duplicate ToolCall ID {id:?}"
            ));
        }
    }
    for (call, result) in calls.iter().zip(results) {
        if result.tool_call_id != call.tool_call_id {
            return Err(format!(
                "invalid message history: ToolResult {} does not match ToolCall {}",
                result.id, call.id
            ));
        }
    }

    if results.len() == calls.len() {
        Ok(None)
    } else {
        Ok(Some(calls[results.len()].clone()))
    }
}

pub(super) enum ToolExecutionClaim {
    Claimed { tool_execution_id: String },
    AlreadyExists,
}

pub(super) async fn claim_tool_execution(
    system: &System,
    agent_id: &str,
    message_id: i64,
) -> Result<ToolExecutionClaim, ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([SystemLockRequest::AgentTransaction {
            agent_id: agent_id.to_owned(),
        }])
        .await;
    let agent_id = agent_id.to_owned();
    flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let existing = entity::tool_execution::Entity::find()
                    .filter(entity::tool_execution::Column::MessageId.eq(message_id))
                    .filter(entity::tool_execution::Column::AgentId.eq(agent_id.as_str()))
                    .one(transaction)
                    .await?;
                if existing.is_some() {
                    return Ok(ToolExecutionClaim::AlreadyExists);
                }

                let tool_execution_id = uuid::Uuid::new_v4().to_string();
                entity::tool_execution::ActiveModel {
                    id: Set(tool_execution_id.clone()),
                    message_id: Set(message_id),
                    agent_id: Set(agent_id.clone()),
                    started_at: Set(chrono::Utc::now().timestamp_millis()),
                }
                .insert(transaction)
                .await?;
                Ok(ToolExecutionClaim::Claimed { tool_execution_id })
            })
            .await,
    )
}

fn text_tool_result(text: String) -> RawToolResult {
    RawToolResult {
        text,
        media_list: Vec::new(),
    }
}

pub(super) async fn execute_tool_call(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    tool_call: entity::agent_message::Model,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let tool_call_id =
        match required_field(tool_call.tool_call_id.clone(), "tool_call_id", tool_call.id) {
            Ok(id) if !id.is_empty() => id,
            Ok(_) => {
                return Ok(Err(format!(
                    "invalid message history: ToolCall {} has an empty ID",
                    tool_call.id
                )));
            }
            Err(error) => return Ok(Err(error)),
        };
    let tool_name = match required_field(tool_call.tool_name.clone(), "tool_name", tool_call.id) {
        Ok(name) if !name.trim().is_empty() => name,
        Ok(_) => {
            return Ok(Err(format!(
                "invalid message history: ToolCall {} has an empty name",
                tool_call.id
            )));
        }
        Err(error) => return Ok(Err(error)),
    };
    let arguments = match required_field(
        tool_call.tool_arguments.clone(),
        "tool_arguments",
        tool_call.id,
    ) {
        Ok(arguments) => arguments,
        Err(error) => return Ok(Err(error)),
    };
    // 认领记录先提交，之后才可以产生工具副作用。
    match claim_tool_execution(system, agent_id, tool_call.id).await? {
        ToolExecutionClaim::AlreadyExists => {
            persist_tool_result(
                system,
                agent_id,
                tool_call_id,
                text_tool_result(prompt::fill_tool_error(
                    &tool_name,
                    None,
                    "工具执行异常，结果未知，副作用未知",
                )),
            )
            .await?;
            Ok(Ok(AgentActorState::Running))
        }
        ToolExecutionClaim::Claimed { tool_execution_id } => {
            let cancellation = CancellationToken::new();
            let outcome = system.tool_store().execute(
                system.clone(),
                agent_id,
                &tool_name,
                &arguments,
                cancellation.clone(),
            );
            match outcome {
                Ok(ToolExecOutcome::Sync(task)) => {
                    let tool_future =
                        async move { Ok::<ToolExecResult, ToolStoreExecuteError>(task.await) };
                    let state = drive_tool_execution(
                        system,
                        agent_id,
                        command_queue,
                        tool_call_id,
                        tool_name.clone(),
                        None,
                        cancellation,
                        tool_future,
                    )
                    .await?;
                    Ok(Ok(state))
                }
                Ok(ToolExecOutcome::Async {
                    title,
                    receipt,
                    task,
                }) => {
                    let async_tool_execution_id = uuid::Uuid::new_v4().to_string();
                    persist_async_tool_receipt(
                        system,
                        agent_id,
                        tool_call_id,
                        receipt,
                        tool_execution_id,
                        async_tool_execution_id.clone(),
                    )
                    .await?;
                    system
                        .async_tool_supervisor()
                        .accept_async_tool_call(title, async_tool_execution_id, cancellation, task)
                        .await?;
                    // 异步工具不经过 drive_tool_execution，因此不响应 Actor 的 Pause/Stop。
                    Ok(Ok(AgentActorState::Running))
                }
                Err(error) => {
                    let tool_future = async move { Err(error) };
                    let state = drive_tool_execution(
                        system,
                        agent_id,
                        command_queue,
                        tool_call_id,
                        tool_name.clone(),
                        None,
                        cancellation,
                        tool_future,
                    )
                    .await?;
                    Ok(Ok(state))
                }
            }
        }
    }
}

pub(super) async fn drive_tool_execution<F>(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    tool_call_id: String,
    tool_name: String,
    tool_title: Option<String>,
    cancellation: CancellationToken,
    tool_future: F,
) -> Result<AgentActorState, ActorFatalError>
where
    F: Future<Output = Result<ToolExecResult, ToolStoreExecuteError>> + Send,
{
    tokio::pin!(tool_future);
    let mut actor_state = AgentActorState::Running;
    let result = loop {
        tokio::select! {
            command = receive_latest_command(command_queue) => {
                match apply_operation_command(system, agent_id, actor_state, command).await? {
                    OperationCommandAction::Continue(next_state) => {
                        actor_state = next_state;
                    }
                    OperationCommandAction::Stop => {
                        set_actor_state(system, agent_id, AgentActorState::Stopping).await?;
                        cancellation.cancel();
                        // 即使工具与取消同时完成，也只保留保守的未知结果。
                        let _ = (&mut tool_future).await;
                        persist_tool_result(
                            system,
                            agent_id,
                            tool_call_id,
                            text_tool_result(prompt::fill_tool_cancel(&tool_name, tool_title.as_deref())),
                        )
                        .await?;
                        set_actor_state(system, agent_id, AgentActorState::Stopped).await?;
                        return Ok(AgentActorState::Stopped);
                    }
                }
            }
            result = &mut tool_future => break result,
        }
    };
    let result = match result {
        Ok(Some(Ok(result))) => RawToolResult {
            text: prompt::fill_tool_success(&tool_name, tool_title.as_deref(), &result.text),
            media_list: result.media_list,
        },
        Ok(Some(Err(error))) => text_tool_result(prompt::fill_tool_error(
            &tool_name,
            tool_title.as_deref(),
            &error,
        )),
        Ok(None) => text_tool_result(prompt::fill_tool_cancel(&tool_name, tool_title.as_deref())),
        Err(error) => text_tool_result(prompt::fill_tool_error(
            &tool_name,
            tool_title.as_deref(),
            &error.to_string(),
        )),
    };
    persist_tool_result(system, agent_id, tool_call_id, result).await?;
    if actor_state == AgentActorState::Pausing {
        set_actor_state(system, agent_id, AgentActorState::Paused).await?;
        Ok(AgentActorState::Paused)
    } else {
        Ok(AgentActorState::Running)
    }
}

async fn persist_tool_result(
    system: &System,
    agent_id: &str,
    tool_call_id: String,
    result: RawToolResult,
) -> Result<(), ActorFatalError> {
    persist_tool_result_inner(system, agent_id, tool_call_id, result, None).await
}

async fn persist_async_tool_receipt(
    system: &System,
    agent_id: &str,
    tool_call_id: String,
    result: RawToolResult,
    tool_execution_id: String,
    async_tool_execution_id: String,
) -> Result<(), ActorFatalError> {
    persist_tool_result_inner(
        system,
        agent_id,
        tool_call_id,
        result,
        Some((tool_execution_id, async_tool_execution_id)),
    )
    .await
}

async fn persist_tool_result_inner(
    system: &System,
    agent_id: &str,
    tool_call_id: String,
    result: RawToolResult,
    async_execution: Option<(String, String)>,
) -> Result<(), ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::AgentEventHub {
                agent_id: agent_id.to_owned(),
            },
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let message = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                if let Some((tool_execution_id, async_tool_execution_id)) = &async_execution {
                    entity::async_tool_execution::ActiveModel {
                        id: Set(async_tool_execution_id.clone()),
                        tool_execution_id: Set(tool_execution_id.clone()),
                        agent_id: Set(agent_id_for_transaction.clone()),
                    }
                    .insert(transaction)
                    .await?;
                }
                let message = entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set(agent_id_for_transaction),
                    message_type: Set(AbstractMessageType::ToolResult.to_string()),
                    text: Set(Some(result.text)),
                    tool_call_id: Set(Some(tool_call_id)),
                    tool_name: Set(None),
                    tool_arguments: Set(None),
                    async_tool_execution_id: Set(None),
                    created_at: Set(chrono::Utc::now().timestamp_millis()),
                }
                .insert(transaction)
                .await?;

                let mut media_models = Vec::with_capacity(result.media_list.len());
                for (position, media) in result.media_list.into_iter().enumerate() {
                    let media = entity::agent_message_media::ActiveModel {
                        id: Set(uuid::Uuid::new_v4().to_string()),
                        message_id: Set(message.id),
                        position: Set(position as i64),
                        mime: Set(media.mime),
                        blob: Set(media.blob),
                        preview_blob: Set(None),
                    }
                    .insert(transaction)
                    .await?;
                    media_models.push(media);
                }
                Ok(message_to_vo(message, media_models))
            })
            .await,
    )?;
    system
        .agent_event_hub()
        .publish(agent_id, AgentEvent::MessageAppended { message })
        .await?;
    Ok(())
}
