use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};
use thiserror::Error;

use crate::{
    service::{
        agent_command_hub::AgentCommand, agent_event_hub::AgentEvent, persistence::entity,
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest},
    types::AbstractMessageType,
};

use super::{
    command::{actor_command_queue, apply_running_command, receive_latest_command},
    error::{ActorFatalError, flatten_transaction, panic_payload_to_string},
    inference::run_inference_with_command_check,
    message::{InboxMovePolicy, load_message_models, message_type, move_inbox_if_user_exists},
    state::{AgentActorState, load_actor_state, set_actor_state},
    tool::{execute_tool_call, next_tool_call},
};

pub fn spawn_agent_actor(system: System, agent_id: String) -> Result<(), SpawnAgentActorError> {
    tokio::spawn(async move {
        let result = AssertUnwindSafe(run_agent_actor(system.clone(), agent_id.clone()))
            .catch_unwind()
            .await;
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(payload) => Some(panic_payload_to_string(payload)),
        };

        if let Some(error) = error {
            tracing::error!(agent_id = %agent_id, error = %error, "agent actor terminated abnormally");
            system.request_immediate_shutdown();
        }
    });
    Ok(())
}

pub(super) async fn run_agent_actor(
    system: System,
    agent_id: String,
) -> Result<(), ActorFatalError> {
    let command_queue = actor_command_queue(&system, &agent_id).await?;
    let mut actor_state = load_actor_state(&system, &agent_id).await?;

    loop {
        actor_state = match actor_state {
            AgentActorState::Running => {
                apply_running_command(&system, &agent_id, &command_queue).await?
            }
            AgentActorState::Pausing => {
                // 正常 Pause 收尾不会把 Pausing 带回循环顶部；此处只处理崩溃恢复。
                set_actor_state(&system, &agent_id, AgentActorState::Paused).await?;
                AgentActorState::Paused
            }
            AgentActorState::Paused => match receive_latest_command(&command_queue).await {
                AgentCommand::Stop => {
                    set_actor_state(&system, &agent_id, AgentActorState::Stopped).await?;
                    AgentActorState::Stopped
                }
                AgentCommand::Resume => {
                    set_actor_state(&system, &agent_id, AgentActorState::Running).await?;
                    AgentActorState::Running
                }
                AgentCommand::Pause => AgentActorState::Paused,
            },
            AgentActorState::Stopping => {
                // 正常 Stop 收尾不会把 Stopping 带回循环顶部；此处只处理崩溃恢复。
                set_actor_state(&system, &agent_id, AgentActorState::Stopped).await?;
                AgentActorState::Stopped
            }
            AgentActorState::Stopped => match receive_latest_command(&command_queue).await {
                AgentCommand::Stop => AgentActorState::Stopped,
                AgentCommand::Resume => {
                    set_actor_state(&system, &agent_id, AgentActorState::Running).await?;
                    AgentActorState::Running
                }
                AgentCommand::Pause => {
                    set_actor_state(&system, &agent_id, AgentActorState::Paused).await?;
                    AgentActorState::Paused
                }
            },
            AgentActorState::NoActor => {
                return Err(ActorFatalError::InvariantViolated(
                    "an online Actor cannot be in NoActor state".to_owned(),
                ));
            }
        };
        if actor_state != AgentActorState::Running {
            continue;
        }

        let messages = load_message_models(&system, &agent_id).await?;
        let last_message = messages
            .iter()
            .rev()
            .find(|message| message_type(message) != Some(AbstractMessageType::System))
            .cloned();

        let Some(last_message) = last_message else {
            if move_inbox_if_user_exists(&system, &agent_id, InboxMovePolicy::AnyUser).await? {
                continue;
            }
            if finish_actor_if_inbox_empty(&system, &agent_id, false).await? {
                return Ok(());
            }
            continue;
        };

        let Some(last_message_type) = message_type(&last_message) else {
            return exit_actor_with_error(
                &system,
                &agent_id,
                format!("unknown message type: {}", last_message.message_type),
            )
            .await;
        };

        match last_message_type {
            AbstractMessageType::User => {
                match run_inference_with_command_check(
                    &system,
                    &agent_id,
                    &command_queue,
                    InboxMovePolicy::AnyUser,
                )
                .await?
                {
                    Ok(next_state) => actor_state = next_state,
                    Err(error) => return exit_actor_with_error(&system, &agent_id, error).await,
                }
            }
            AbstractMessageType::ToolCall | AbstractMessageType::ToolResult => {
                let next_tool_call = match next_tool_call(&messages) {
                    Ok(next_tool_call) => next_tool_call,
                    Err(error) => {
                        return exit_actor_with_error(&system, &agent_id, error).await;
                    }
                };

                if let Some(tool_call) = next_tool_call {
                    actor_state = apply_running_command(&system, &agent_id, &command_queue).await?;
                    if actor_state != AgentActorState::Running {
                        continue;
                    }
                    match execute_tool_call(&system, &agent_id, &command_queue, tool_call).await? {
                        Ok(next_state) => actor_state = next_state,
                        Err(error) => {
                            return exit_actor_with_error(&system, &agent_id, error).await;
                        }
                    }
                } else {
                    match run_inference_with_command_check(
                        &system,
                        &agent_id,
                        &command_queue,
                        InboxMovePolicy::CutInUser,
                    )
                    .await?
                    {
                        Ok(next_state) => actor_state = next_state,
                        Err(error) => {
                            return exit_actor_with_error(&system, &agent_id, error).await;
                        }
                    }
                }
            }
            AbstractMessageType::Output => {
                if move_inbox_if_user_exists(&system, &agent_id, InboxMovePolicy::AnyUser).await? {
                    continue;
                }
                if finish_actor_if_inbox_empty(&system, &agent_id, true).await? {
                    return Ok(());
                }
            }
            AbstractMessageType::Cot => {
                return exit_actor_with_error(
                    &system,
                    &agent_id,
                    "invalid message history: Cot cannot be the last non-system message",
                )
                .await;
            }
            AbstractMessageType::System => {
                return Err(ActorFatalError::InvariantViolated(
                    "unexpected trailing System message".to_owned(),
                ));
            }
        }
    }
}

#[derive(Error, Debug)]
pub enum SpawnAgentActorError {}

pub(super) async fn finish_actor_if_inbox_empty(
    system: &System,
    agent_id: &str,
    has_final_output: bool,
) -> Result<bool, ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::AgentEventHub {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::ServerEventHub,
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let agent = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let user_inbox = entity::agent_inbox::Entity::find()
                    .filter(
                        entity::agent_inbox::Column::AgentId.eq(agent_id_for_transaction.as_str()),
                    )
                    .filter(
                        entity::agent_inbox::Column::MessageType
                            .eq(AbstractMessageType::User.to_string()),
                    )
                    .one(transaction)
                    .await?;
                if user_inbox.is_some() {
                    return Ok(None);
                }

                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| {
                        ActorFatalError::AgentNotFound(agent_id_for_transaction.clone())
                    })?;
                let agent = entity::agent::ActiveModel {
                    id: Set(agent.id),
                    actor_running: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(None),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok(Some(agent))
            })
            .await,
    )?;

    let Some(agent) = agent else {
        return Ok(false);
    };
    if has_final_output {
        system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::FinalOutput)
            .await?;
    }
    system.server_event_hub().publish(ServerEvent::AgentUpdate {
        agent: agent.into(),
    });
    Ok(true)
}

async fn exit_actor_with_error(
    system: &System,
    agent_id: &str,
    error: impl Into<String>,
) -> Result<(), ActorFatalError> {
    let error = error.into();
    tracing::error!(agent_id = %agent_id, error = %error, "agent actor stopped");
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::AgentEventHub {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::ServerEventHub,
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let agent = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| {
                        ActorFatalError::AgentNotFound(agent_id_for_transaction.clone())
                    })?;
                let agent = entity::agent::ActiveModel {
                    id: Set(agent.id),
                    actor_running: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(Some(error)),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok(agent)
            })
            .await,
    )?;
    system.server_event_hub().publish(ServerEvent::AgentUpdate {
        agent: agent.into(),
    });
    Ok(())
}
