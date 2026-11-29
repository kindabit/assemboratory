use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
};

use crate::{
    service::{
        agent_command_hub::AgentCommandQueue,
        agent_event_hub::AgentEvent,
        persistence::entity,
        provider::{self, RequestParameterBundle},
        provider_store::types::{Format, Preset},
        secret_store,
    },
    system::{System, SystemLockRequest},
    types::{
        AbstractCotMessage, AbstractMedia, AbstractMessage, AbstractMessageType,
        AbstractOutputMessage, AbstractSystemMessage, AbstractToolCallMessage,
        AbstractToolResultMessage, AbstractUserMessage, ModelResponse, ModelResponseFinishReason,
        NetworkParameter,
    },
};

use super::{
    command::{
        OperationCommandAction, apply_operation_command, apply_running_command,
        receive_latest_command,
    },
    error::{ActorFatalError, flatten_transaction},
    message::{message_to_vo, move_inbox_if_user_exists, required_field},
    state::{AgentActorState, set_actor_state},
};

struct InferenceSnapshot {
    agent: entity::agent::Model,
    messages: Vec<(
        entity::agent_message::Model,
        Vec<entity::agent_message_media::Model>,
    )>,
}

async fn load_inference_snapshot(
    system: &System,
    agent_id: &str,
) -> Result<InferenceSnapshot, ActorFatalError> {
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
                let agent = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| ActorFatalError::AgentNotFound(agent_id.clone()))?;
                let mut messages = entity::agent_message::Entity::find()
                    .filter(entity::agent_message::Column::AgentId.eq(agent_id.as_str()))
                    .order_by_asc(entity::agent_message::Column::Id)
                    .find_with_related(entity::agent_message_media::Entity)
                    .all(transaction)
                    .await?;
                for (_, media) in &mut messages {
                    media.sort_by_key(|media| media.position);
                }
                Ok(InferenceSnapshot { agent, messages })
            })
            .await,
    )
}

async fn publish_agent_event(
    system: &System,
    agent_id: &str,
    event: AgentEvent,
) -> Result<(), ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([SystemLockRequest::AgentEventHub {
            agent_id: agent_id.to_owned(),
        }])
        .await;
    system.agent_event_hub().publish(agent_id, event).await?;
    Ok(())
}

pub(super) async fn run_inference_with_command_check(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let state = apply_running_command(system, agent_id, command_queue).await?;
    if state != AgentActorState::Running {
        return Ok(Ok(state));
    }
    // 每次真正发起推理前都合并等待中的 System/User。
    move_inbox_if_user_exists(system, agent_id).await?;
    run_inference(system, agent_id, command_queue).await
}

async fn run_inference(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let snapshot = load_inference_snapshot(system, agent_id).await?;
    publish_agent_event(system, agent_id, AgentEvent::InferenceStarted).await?;

    let request = match create_stream_request(system, snapshot).await {
        Ok(request) => request,
        Err(error) => return finish_inference_with_error(system, agent_id, error).await,
    };
    drive_inference_request(system, agent_id, command_queue, request).await
}

pub(super) async fn drive_inference_request(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    request: provider::StreamRequest,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let mut request = request;
    let mut actor_state = AgentActorState::Running;
    loop {
        tokio::select! {
            command = receive_latest_command(command_queue) => {
                match apply_operation_command(system, agent_id, actor_state, command).await? {
                    OperationCommandAction::Continue(next_state) => {
                        actor_state = next_state;
                    }
                    OperationCommandAction::Stop => {
                        set_actor_state(system, agent_id, AgentActorState::Stopping).await?;
                        drop(request);
                        publish_agent_event(system, agent_id, AgentEvent::InferenceFinished).await?;
                        set_actor_state(system, agent_id, AgentActorState::Stopped).await?;
                        return Ok(Ok(AgentActorState::Stopped));
                    }
                }
            }
            next = request.next() => {
                match next {
                    Some(Ok(delta)) => {
                        publish_agent_event(system, agent_id, AgentEvent::ModelDelta { delta }).await?;
                    }
                    Some(Err(error)) => {
                        return finish_inference_with_error(
                            system,
                            agent_id,
                            format!("model response stream failed: {error}"),
                        )
                        .await;
                    }
                    None => break,
                }
            }
        }
    }

    let response = match request.into_response() {
        Ok(response) => response,
        Err(error) => {
            return finish_inference_with_error(
                system,
                agent_id,
                format!("incomplete model response: {error}"),
            )
            .await;
        }
    };
    let output = match validate_model_response(response) {
        Ok(output) => output,
        Err(error) => return finish_inference_with_error(system, agent_id, error).await,
    };
    persist_model_output(system, agent_id, output).await?;
    publish_agent_event(system, agent_id, AgentEvent::InferenceFinished).await?;
    if actor_state == AgentActorState::Pausing {
        set_actor_state(system, agent_id, AgentActorState::Paused).await?;
        Ok(Ok(AgentActorState::Paused))
    } else {
        Ok(Ok(AgentActorState::Running))
    }
}

async fn finish_inference_with_error(
    system: &System,
    agent_id: &str,
    error: String,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    publish_agent_event(system, agent_id, AgentEvent::InferenceFinished).await?;
    Ok(Err(error))
}

async fn create_stream_request(
    system: &System,
    snapshot: InferenceSnapshot,
) -> Result<provider::StreamRequest, String> {
    let InferenceSnapshot { agent, messages } = snapshot;
    let format = Format::from_string(&agent.format)
        .ok_or_else(|| format!("invalid provider format: {}", agent.format))?;
    let preset = Preset::from_string(&agent.preset)
        .ok_or_else(|| format!("invalid provider preset: {}", agent.preset))?;
    let network_parameter: NetworkParameter =
        serde_json::from_value(agent.network_parameter.clone()).map_err(|error| {
            format!(
                "invalid network parameter {}: {error}",
                agent.network_parameter
            )
        })?;
    system
        .provider_store()
        .validate_quad(&agent.provider_id, &agent.model_id, format, preset)
        .map_err(|error| format!("invalid agent provider configuration: {error}"))?;
    let messages = messages
        .into_iter()
        .map(|(message, media)| abstract_message_from_persistence(message, media))
        .collect::<Result<Vec<_>, _>>()?;
    let key = secret_store::get(&agent.key_ref)
        .await
        .map_err(|error| format!("failed to get provider API key: {error}"))?;

    provider::create_stream_request(
        RequestParameterBundle {
            provider_id: agent.provider_id,
            model_id: agent.model_id,
            format,
            preset,
            key,
            messages,
            network_parameter,
        },
        system.tool_store(),
        system.provider_store(),
    )
    .await
    .map_err(|error| format!("failed to create model request: {error}"))
}

fn abstract_message_from_persistence(
    message: entity::agent_message::Model,
    media: Vec<entity::agent_message_media::Model>,
) -> Result<AbstractMessage, String> {
    let message_type = AbstractMessageType::from_string(&message.message_type)
        .ok_or_else(|| format!("unknown message type: {}", message.message_type))?;
    if !matches!(
        message_type,
        AbstractMessageType::User | AbstractMessageType::ToolResult
    ) && !media.is_empty()
    {
        return Err(format!(
            "message {} of type {} unexpectedly contains media",
            message.id, message.message_type
        ));
    }
    let media_list = media
        .into_iter()
        .map(|media| AbstractMedia {
            mime: media.mime,
            blob: media.blob,
        })
        .collect();

    match message_type {
        AbstractMessageType::System => Ok(AbstractMessage::System(AbstractSystemMessage {
            text: message.text.unwrap_or_default(),
        })),
        AbstractMessageType::User => Ok(AbstractMessage::User(AbstractUserMessage {
            text: message.text.unwrap_or_default(),
            media_list,
        })),
        AbstractMessageType::Cot => Ok(AbstractMessage::Cot(AbstractCotMessage {
            text: required_field(message.text, "text", message.id)?,
        })),
        AbstractMessageType::Output => Ok(AbstractMessage::Output(AbstractOutputMessage {
            text: required_field(message.text, "text", message.id)?,
        })),
        AbstractMessageType::ToolCall => Ok(AbstractMessage::ToolCall(AbstractToolCallMessage {
            id: required_field(message.tool_call_id, "tool_call_id", message.id)?,
            name: required_field(message.tool_name, "tool_name", message.id)?,
            arguments: required_field(message.tool_arguments, "tool_arguments", message.id)?,
        })),
        AbstractMessageType::ToolResult => {
            Ok(AbstractMessage::ToolResult(AbstractToolResultMessage {
                id: required_field(message.tool_call_id, "tool_call_id", message.id)?,
                text: message.text.unwrap_or_default(),
                media_list,
            }))
        }
    }
}

pub(super) fn validate_model_response(
    response: ModelResponse,
) -> Result<Vec<AbstractMessage>, String> {
    let ModelResponse {
        output,
        cot,
        tool_calls,
        finish_reason,
        usage,
    } = response;

    if usage.prompt_tokens < 0
        || usage.completion_tokens < 0
        || usage.cache_hit_tokens.is_some_and(|value| value < 0)
        || usage.cache_miss_tokens.is_some_and(|value| value < 0)
    {
        return Err("invalid model response: token usage cannot be negative".to_owned());
    }
    if let (Some(hit), Some(miss)) = (usage.cache_hit_tokens, usage.cache_miss_tokens)
        && i64::from(hit) + i64::from(miss) != i64::from(usage.prompt_tokens)
    {
        return Err(
            "invalid model response: cached and uncached prompt tokens do not add up".to_owned(),
        );
    }

    if !matches!(
        finish_reason,
        ModelResponseFinishReason::Stop | ModelResponseFinishReason::ToolCalls
    ) {
        return Err(format!(
            "invalid model response: unsuccessful finish reason {}",
            finish_reason.to_string()
        ));
    }
    if tool_calls.is_empty() {
        if output.text.is_empty() {
            return Err(
                "invalid model response: a response without ToolCall must contain Output"
                    .to_owned(),
            );
        }
        if finish_reason == ModelResponseFinishReason::ToolCalls {
            return Err(
                "invalid model response: ToolCalls finish reason without ToolCall".to_owned(),
            );
        }
    }

    // StreamRequest 的 Vec 下标就是远端 index，因此此处顺序即 index 顺序。
    let mut tool_call_ids = std::collections::HashSet::new();
    for (index, tool_call) in tool_calls.iter().enumerate() {
        if tool_call.id.trim().is_empty() {
            return Err(format!(
                "invalid model response: ToolCall at index {index} has an empty ID"
            ));
        }
        if !tool_call_ids.insert(tool_call.id.as_str()) {
            return Err(format!(
                "invalid model response: duplicate tool_call_id {:?}",
                tool_call.id
            ));
        }
        if tool_call.name.trim().is_empty() {
            return Err(format!(
                "invalid model response: ToolCall at index {index} has an empty name"
            ));
        }
        serde_json::from_str::<serde_json::Value>(&tool_call.arguments).map_err(|error| {
            format!(
                "invalid model response: ToolCall at index {index} has invalid JSON arguments: {error}"
            )
        })?;
    }

    let mut messages = Vec::with_capacity(tool_calls.len() + 2);
    if !cot.text.is_empty() {
        messages.push(AbstractMessage::Cot(cot));
    }
    if !output.text.is_empty() {
        messages.push(AbstractMessage::Output(output));
    }
    messages.extend(tool_calls.into_iter().map(AbstractMessage::ToolCall));
    Ok(messages)
}

async fn persist_model_output(
    system: &System,
    agent_id: &str,
    output: Vec<AbstractMessage>,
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
    let created_at = chrono::Utc::now().timestamp_millis();
    let messages = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let mut messages = Vec::with_capacity(output.len());
                for message in output {
                    let (message_type, text, tool_call_id, tool_name, tool_arguments) =
                        match message {
                            AbstractMessage::Cot(message) => (
                                AbstractMessageType::Cot,
                                Some(message.text),
                                None,
                                None,
                                None,
                            ),
                            AbstractMessage::Output(message) => (
                                AbstractMessageType::Output,
                                Some(message.text),
                                None,
                                None,
                                None,
                            ),
                            AbstractMessage::ToolCall(message) => (
                                AbstractMessageType::ToolCall,
                                None,
                                Some(message.id),
                                Some(message.name),
                                Some(message.arguments),
                            ),
                            _ => {
                                return Err(ActorFatalError::InvariantViolated(
                                    "model output contains a non-model message".to_owned(),
                                ));
                            }
                        };
                    let message = entity::agent_message::ActiveModel {
                        id: NotSet,
                        agent_id: Set(agent_id_for_transaction.clone()),
                        message_type: Set(message_type.to_string()),
                        text: Set(text),
                        tool_call_id: Set(tool_call_id),
                        tool_name: Set(tool_name),
                        tool_arguments: Set(tool_arguments),
                        async_tool_execution_id: Set(None),
                        created_at: Set(created_at),
                    }
                    .insert(transaction)
                    .await?;
                    messages.push(message_to_vo(message, Vec::new()));
                }
                Ok(messages)
            })
            .await,
    )?;

    for message in messages {
        system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::MessageAppended { message })
            .await?;
    }
    Ok(())
}
