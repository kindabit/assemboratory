use std::time::{Duration, Instant};

use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
};
use thiserror::Error;

use crate::{
    service::{
        agent_command_hub::AgentCommandQueue, agent_event_hub::AgentEvent,
        inference_request::create_request_parameter_bundle, persistence::entity, provider,
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest},
    types::{
        AbstractMessage, AbstractMessageType, ModelResponse, ModelResponseFinishReason,
        ModelResponseUsage,
    },
};

use super::{
    command::{
        OperationCommandAction, apply_operation_command, apply_running_command,
        receive_latest_command, take_latest_command,
    },
    error::{ActorFatalError, flatten_transaction},
    message::{InboxMovePolicy, message_to_vo, move_inbox_if_user_exists},
    state::{AgentActorState, set_actor_state},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RetryKind {
    Network,
    Server,
    MalformedOutput,
}

impl RetryKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Server => "server",
            Self::MalformedOutput => "malformed_output",
        }
    }
}

#[derive(Error, Debug)]
#[error("{message}")]
pub(super) struct InferenceError {
    message: String,
    retry_kind: Option<RetryKind>,
}

impl InferenceError {
    fn non_retryable(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry_kind: None,
        }
    }

    fn malformed_output(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retry_kind: Some(RetryKind::MalformedOutput),
        }
    }

    pub(super) fn from_create_error(error: provider::CreateStreamRequestError) -> Self {
        Self::from_create_error_with_context(error, "failed to create model request")
    }

    fn from_create_error_with_context(
        error: provider::CreateStreamRequestError,
        context: &str,
    ) -> Self {
        use provider::CreateStreamRequestError as Error;

        let retry_kind = match &error {
            Error::RequestTimeout | Error::ConnectionError { .. } => Some(RetryKind::Network),
            Error::HttpStatusError { status_code, .. }
                if matches!(*status_code, 408 | 429) || (500..=599).contains(status_code) =>
            {
                Some(RetryKind::Server)
            }
            Error::InvalidResponse { .. } => Some(RetryKind::MalformedOutput),
            _ => None,
        };
        Self {
            message: format!("{context}: {error}"),
            retry_kind,
        }
    }

    fn from_stream_error(error: provider::StreamRequestNextError) -> Self {
        match error {
            provider::StreamRequestNextError::CreateStreamRequestError(error) => {
                Self::from_create_error_with_context(error, "model response stream failed")
            }
            error @ provider::StreamRequestNextError::InvalidToolCallIndex { .. } => {
                Self::malformed_output(format!("model response stream failed: {error}"))
            }
        }
    }

    pub(super) fn retry_kind(&self) -> Option<RetryKind> {
        self.retry_kind
    }
}

pub(super) fn retryable_finish_reason_error(
    finish_reason: &ModelResponseFinishReason,
) -> Option<InferenceError> {
    let retry_kind = match finish_reason {
        ModelResponseFinishReason::NetworkError => RetryKind::Network,
        ModelResponseFinishReason::InsufficientSystemResource => RetryKind::Server,
        _ => return None,
    };
    Some(InferenceError {
        message: format!(
            "invalid model response: unsuccessful finish reason {}",
            finish_reason.to_string()
        ),
        retry_kind: Some(retry_kind),
    })
}

#[derive(Debug)]
pub(super) struct InferenceFailure {
    error: InferenceError,
    actor_state: AgentActorState,
}

#[derive(Clone, Copy)]
pub(super) struct RetryPolicy {
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
}

impl RetryPolicy {
    fn from_agent(agent: &entity::agent::Model) -> Self {
        Self {
            network_error_retry: agent.network_error_retry,
            server_error_retry: agent.server_error_retry,
            malformed_output_retry: agent.malformed_output_retry,
        }
    }

    fn limit(self, kind: RetryKind) -> i64 {
        match kind {
            RetryKind::Network => self.network_error_retry,
            RetryKind::Server => self.server_error_retry,
            RetryKind::MalformedOutput => self.malformed_output_retry,
        }
    }
}

#[derive(Default)]
pub(super) struct RetryTracker {
    network: i64,
    server: i64,
    malformed_output: i64,
}

impl RetryTracker {
    /// 返回本次重试的序号；各类别的额度独立计算。
    pub(super) fn next_retry(&mut self, kind: RetryKind, policy: RetryPolicy) -> Option<i64> {
        let retries = match kind {
            RetryKind::Network => &mut self.network,
            RetryKind::Server => &mut self.server,
            RetryKind::MalformedOutput => &mut self.malformed_output,
        };
        let limit = policy.limit(kind);
        if limit >= 0 && *retries >= limit {
            return None;
        }
        // 无限重试的计数器最终也保持饱和，不会因溢出中断 Actor。
        *retries = retries.saturating_add(1);
        Some(*retries)
    }
}

/// 极短的流式请求会让除法结果失去意义；至少按 1 毫秒计。
const MIN_TPS_ELAPSED: Duration = Duration::from_millis(1);

fn average_tps(completion_tokens: i32, elapsed: Duration) -> i32 {
    if completion_tokens <= 0 {
        return 0;
    }
    let seconds = elapsed.max(MIN_TPS_ELAPSED).as_secs_f64();
    let tps = f64::from(completion_tokens) / seconds;
    if !tps.is_finite() {
        return 0;
    }
    // 只要有输出 token，就至少记为 1 tokens/s，避免 UI 把极慢的生成误判为“没有数据”。
    tps.round().clamp(1.0, f64::from(i32::MAX)) as i32
}

fn cache_hit_rate(usage: &ModelResponseUsage) -> f32 {
    if usage.prompt_tokens <= 0 {
        return 0.0;
    }
    let hit_tokens = usage
        .cache_hit_tokens
        .or_else(|| {
            usage
                .cache_miss_tokens
                .map(|miss| usage.prompt_tokens.saturating_sub(miss))
        })
        .unwrap_or(0)
        .clamp(0, usage.prompt_tokens);
    hit_tokens as f32 / usage.prompt_tokens as f32
}

pub(super) async fn load_inference_input(
    system: &System,
    agent_id: &str,
) -> Result<
    (
        entity::agent::Model,
        Vec<(
            entity::agent_message::Model,
            Vec<entity::agent_message_media::Model>,
        )>,
    ),
    ActorFatalError,
> {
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
                Ok((agent, messages))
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

async fn record_inference_request_time(
    system: &System,
    agent_id: &str,
) -> Result<(), ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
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
                    last_inference_request_time: Set(Some(chrono::Utc::now().timestamp_millis())),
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

pub(super) async fn run_inference_with_command_check(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    inbox_move_policy: InboxMovePolicy,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let state = apply_running_command(system, agent_id, command_queue).await?;
    if state != AgentActorState::Running {
        return Ok(Ok(state));
    }
    // 普通推理由任意 User 触发搬运；ToolResult 后只允许插队 User 提前触发搬运。
    move_inbox_if_user_exists(system, agent_id, inbox_move_policy).await?;
    run_inference(system, agent_id, command_queue).await
}

async fn run_inference(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
) -> Result<Result<AgentActorState, String>, ActorFatalError> {
    let (agent, messages) = load_inference_input(system, agent_id).await?;
    let request_system = system.clone();
    run_inference_with_retry(
        system,
        agent_id,
        command_queue,
        agent,
        messages,
        move |agent, messages| {
            let system = request_system.clone();
            async move { create_stream_request(&system, agent, messages).await }
        },
    )
    .await
}

pub(super) async fn run_inference_with_retry<F, Fut>(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    agent: entity::agent::Model,
    messages: Vec<(
        entity::agent_message::Model,
        Vec<entity::agent_message_media::Model>,
    )>,
    mut create_request: F,
) -> Result<Result<AgentActorState, String>, ActorFatalError>
where
    F: FnMut(
            entity::agent::Model,
            Vec<(
                entity::agent_message::Model,
                Vec<entity::agent_message_media::Model>,
            )>,
        ) -> Fut
        + Send,
    Fut: Future<Output = Result<provider::StreamRequest, InferenceError>> + Send,
{
    let policy = RetryPolicy::from_agent(&agent);
    let mut retries = RetryTracker::default();
    let mut actor_state = AgentActorState::Running;

    loop {
        record_inference_request_time(system, agent_id).await?;
        publish_agent_event(system, agent_id, AgentEvent::InferenceStarted).await?;
        let attempt = match create_request(agent.clone(), messages.clone()).await {
            Ok(request) => {
                drive_inference_request(system, agent_id, command_queue, actor_state, request)
                    .await?
            }
            Err(error) => finish_inference_with_error(system, agent_id, error, actor_state).await?,
        };
        let failure = match attempt {
            Ok(next_state) => return Ok(Ok(next_state)),
            Err(failure) => failure,
        };
        let Some(kind) = failure.error.retry_kind() else {
            return Ok(Err(failure.error.message));
        };
        let Some(retry) = retries.next_retry(kind, policy) else {
            return Ok(Err(failure.error.message));
        };

        actor_state = apply_command_after_failed_attempt(
            system,
            agent_id,
            command_queue,
            failure.actor_state,
        )
        .await?;
        if matches!(
            actor_state,
            AgentActorState::Paused | AgentActorState::Stopped
        ) {
            return Ok(Ok(actor_state));
        }

        tracing::warn!(
            agent_id,
            error = %failure.error,
            error_kind = kind.as_str(),
            retry,
            retry_limit = policy.limit(kind),
            "model inference attempt failed; retrying"
        );
        // 立即失败且配置为无限重试时，也让其它任务有机会提交命令。
        tokio::task::yield_now().await;
    }
}

async fn apply_command_after_failed_attempt(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    actor_state: AgentActorState,
) -> Result<AgentActorState, ActorFatalError> {
    match actor_state {
        AgentActorState::Running => apply_running_command(system, agent_id, command_queue).await,
        AgentActorState::Pausing => {
            let next_state = match take_latest_command(command_queue).await {
                Some(command) => {
                    match apply_operation_command(system, agent_id, actor_state, command).await? {
                        OperationCommandAction::Continue(next_state) => next_state,
                        OperationCommandAction::Stop => {
                            set_actor_state(system, agent_id, AgentActorState::Stopping).await?;
                            set_actor_state(system, agent_id, AgentActorState::Stopped).await?;
                            return Ok(AgentActorState::Stopped);
                        }
                    }
                }
                None => AgentActorState::Pausing,
            };
            if next_state == AgentActorState::Pausing {
                // 当前尝试已经结束；没有 Resume/Stop 时完成此前请求的 Pause，不再重试。
                set_actor_state(system, agent_id, AgentActorState::Paused).await?;
                Ok(AgentActorState::Paused)
            } else {
                Ok(next_state)
            }
        }
        _ => Err(ActorFatalError::InvariantViolated(format!(
            "invalid actor state after an inference attempt: {actor_state:?}"
        ))),
    }
}

pub(super) async fn drive_inference_request(
    system: &System,
    agent_id: &str,
    command_queue: &AgentCommandQueue,
    mut actor_state: AgentActorState,
    request: provider::StreamRequest,
) -> Result<Result<AgentActorState, InferenceFailure>, ActorFatalError> {
    let started_at = Instant::now();
    let mut request = request;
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
                        publish_agent_event(system, agent_id, AgentEvent::InferenceFinished { is_error: false }).await?;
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
                            InferenceError::from_stream_error(error),
                            actor_state,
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
                InferenceError::malformed_output(format!("incomplete model response: {error}")),
                actor_state,
            )
            .await;
        }
    };
    if let Some(error) = retryable_finish_reason_error(&response.finish_reason) {
        return finish_inference_with_error(system, agent_id, error, actor_state).await;
    }
    let latest_tps = average_tps(response.usage.completion_tokens, started_at.elapsed());
    let latest_cache_hit_rate = cache_hit_rate(&response.usage);
    let context_size =
        i64::from(response.usage.prompt_tokens) + i64::from(response.usage.completion_tokens);
    let usage = response.usage.clone();
    let output = match validate_model_response(response) {
        Ok(output) => output,
        Err(error) => {
            return finish_inference_with_error(
                system,
                agent_id,
                InferenceError::malformed_output(error),
                actor_state,
            )
            .await;
        }
    };
    persist_model_output(
        system,
        agent_id,
        output,
        usage,
        context_size,
        latest_tps,
        latest_cache_hit_rate,
    )
    .await?;
    publish_agent_event(
        system,
        agent_id,
        AgentEvent::InferenceFinished { is_error: false },
    )
    .await?;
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
    error: InferenceError,
    actor_state: AgentActorState,
) -> Result<Result<AgentActorState, InferenceFailure>, ActorFatalError> {
    publish_agent_event(
        system,
        agent_id,
        AgentEvent::InferenceFinished { is_error: true },
    )
    .await?;
    Ok(Err(InferenceFailure { error, actor_state }))
}

async fn create_stream_request(
    system: &System,
    agent: entity::agent::Model,
    messages: Vec<(
        entity::agent_message::Model,
        Vec<entity::agent_message_media::Model>,
    )>,
) -> Result<provider::StreamRequest, InferenceError> {
    let parameter = create_request_parameter_bundle(agent, messages, system.provider_store(), None)
        .await
        .map_err(|error| InferenceError::non_retryable(error.to_string()))?;
    provider::create_stream_request(parameter, system.provider_store())
        .await
        .map_err(InferenceError::from_create_error)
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
        || usage.reasoning_tokens.is_some_and(|value| value < 0)
    {
        return Err("invalid model response: token usage cannot be negative".to_owned());
    }
    if usage
        .reasoning_tokens
        .is_some_and(|reasoning| reasoning > usage.completion_tokens)
    {
        return Err("invalid model response: reasoning tokens exceed completion tokens".to_owned());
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
    usage: ModelResponseUsage,
    context_size: i64,
    latest_tps: i32,
    latest_cache_hit_rate: f32,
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
            SystemLockRequest::ServerEventHub,
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let created_at = chrono::Utc::now().timestamp_millis();
    let (messages, agent) = flatten_transaction(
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
                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| {
                        ActorFatalError::AgentNotFound(agent_id_for_transaction.clone())
                    })?;
                crate::system::usage_statistics::usage_statistics_active_model(
                    created_at,
                    &agent.provider_id,
                    &agent.model_id,
                    &usage,
                )
                .insert(transaction)
                .await?;
                let agent = entity::agent::ActiveModel {
                    id: Set(agent.id),
                    context_size: Set(context_size),
                    latest_tps: Set(latest_tps),
                    latest_cache_hit_rate: Set(latest_cache_hit_rate),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok((messages, agent))
            })
            .await,
    )?;

    for message in messages {
        system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::MessageAppended { message })
            .await?;
    }
    system.server_event_hub().publish(ServerEvent::AgentUpdate {
        agent: agent.into(),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{average_tps, cache_hit_rate};
    use crate::types::ModelResponseUsage;

    fn usage(
        prompt_tokens: i32,
        completion_tokens: i32,
        cache_hit_tokens: Option<i32>,
        cache_miss_tokens: Option<i32>,
    ) -> ModelResponseUsage {
        ModelResponseUsage {
            prompt_tokens,
            completion_tokens,
            cache_hit_tokens,
            cache_miss_tokens,
            reasoning_tokens: None,
        }
    }

    #[test]
    fn average_tps_uses_completion_tokens_and_rounds() {
        assert_eq!(average_tps(0, std::time::Duration::from_secs(1)), 0);
        assert_eq!(average_tps(-1, std::time::Duration::from_secs(1)), 0);
        assert_eq!(average_tps(50, std::time::Duration::from_secs(2)), 25);
        assert_eq!(average_tps(3, std::time::Duration::from_millis(200)), 15);
        assert_eq!(average_tps(1, std::time::Duration::from_secs(3)), 1);
        assert_eq!(average_tps(1, std::time::Duration::ZERO), 1000);
    }

    #[test]
    fn cache_hit_rate_is_a_ratio_between_zero_and_one() {
        assert_eq!(cache_hit_rate(&usage(0, 1, Some(0), None)), 0.0);
        assert_eq!(cache_hit_rate(&usage(100, 1, Some(80), Some(20))), 0.8);
        assert_eq!(cache_hit_rate(&usage(100, 1, None, Some(25))), 0.75);
        assert_eq!(cache_hit_rate(&usage(100, 1, None, None)), 0.0);
        assert_eq!(cache_hit_rate(&usage(100, 1, Some(120), Some(20))), 1.0);
    }
}
