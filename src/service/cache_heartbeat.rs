//! # 保活服务
//!
//! 保活服务定期巡检 Agent 状态，当某个 Agent 同时满足以下条件时：
//! 1. cache_heartbeat_interval > 0 （开启保活）
//! 2. context_size >= cache_heartbeat_minimal_context （上下文达到阈值）
//! 3. last_inference_request_time is Some （至少发起过一次请求）
//! 4. max_cache_heartbeat_time is Some （设置了最大保活期限）
//! 5. 当前时间 < max_cache_heartbeat_time
//! 对该 Agent 发起一次保活请求
//!
//! 保活请求使用 agent 当前的完整历史消息，并在必要时补齐历史消息：
//! 1. 若历史消息以 Output 结尾，则补 dummy User 消息
//! 2. 若历史消息以 ToolCall 结尾，则补 dummy ToolResult 消息直到所有 ToolCall 都配对然后再补 dummy User 消息
//! 3. 若历史消息以 ToolResult 结尾，则为缺少配对的 ToolCall 补 dummy ToolResult 然后再补 dummy User 消息
//! 4. 若历史消息以 User 结尾则将末尾的所有 User 消息均替换为 dummy User 消息
//! 5. 若历史消息以 Cot 或 System 结尾则直接忽略，这种异常情况由 Actor 去处理

use std::{collections::VecDeque, panic::AssertUnwindSafe, time::Duration};

use futures_util::{FutureExt, StreamExt, stream::FuturesUnordered};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    TransactionError,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::{
    service::{persistence::entity, server_event_hub::ServerEvent},
    system::{System, SystemLockRequest},
    types::{AbstractMessage, AbstractMessageType, AbstractToolResultMessage, AbstractUserMessage},
};

use super::{inference_request::create_request_parameter_bundle, provider};

#[derive(Error, Debug)]
enum CacheHeartbeatError {
    #[error(transparent)]
    FailToAccessDatabase(#[from] DbErr),
    #[error(transparent)]
    FailToRecordUsage(#[from] crate::system::usage_statistics::RecordUsageStatisticsError),
}

fn flatten_transaction<T>(
    result: Result<T, TransactionError<CacheHeartbeatError>>,
) -> Result<T, CacheHeartbeatError> {
    match result {
        Ok(value) => Ok(value),
        Err(TransactionError::Connection(error)) => Err(error.into()),
        Err(TransactionError::Transaction(error)) => Err(error),
    }
}

fn panic_payload_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

#[cfg(test)]
mod tests;

const SCAN_INTERVAL: Duration = Duration::from_secs(30);
const MAX_CONCURRENT_HEARTBEATS: usize = 4;
const HEARTBEAT_MAX_TOKENS: u32 = 1;
const HEARTBEAT_PROMPT: &str = "Cache keepalive. Reply with OK.";
const DUMMY_TOOL_RESULT: &str =
    "Cache keepalive placeholder. The actual tool result is unavailable.";

/// 全局缓存保活巡检任务；数据库状态决定每个 Agent 的下一次心跳。
pub(crate) struct CacheHeartbeatService {
    cancellation: CancellationToken,
    task: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl CacheHeartbeatService {
    pub(crate) fn new() -> Self {
        Self {
            cancellation: CancellationToken::new(),
            task: tokio::sync::Mutex::new(None),
        }
    }

    pub(crate) async fn start(&self, system: System) {
        let mut task = self.task.lock().await;
        assert!(
            task.is_none(),
            "cache heartbeat service can only start once"
        );
        let cancellation = self.cancellation.clone();
        *task = Some(tokio::spawn(async move {
            let result = AssertUnwindSafe(run(system.clone(), cancellation))
                .catch_unwind()
                .await;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::error!(error = %error, "cache heartbeat service terminated abnormally");
                    system.request_immediate_shutdown();
                }
                Err(payload) => {
                    tracing::error!(error = %panic_payload_to_string(payload), "cache heartbeat service panicked");
                    system.request_immediate_shutdown();
                }
            }
        }));
    }

    pub(crate) async fn shutdown(&self) {
        self.cancellation.cancel();
        let task = self.task.lock().await.take();
        if let Some(task) = task
            && let Err(error) = task.await
        {
            tracing::error!(%error, "failed to join cache heartbeat service");
        }
    }
}

async fn run(system: System, cancellation: CancellationToken) -> Result<(), CacheHeartbeatError> {
    let mut interval = tokio::time::interval(SCAN_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = cancellation.cancelled() => return Ok(()),
            _ = interval.tick() => {
                // 扫描期间关闭系统会直接取消扫描和所有在途保活请求。
                tokio::select! {
                    _ = cancellation.cancelled() => return Ok(()),
                    result = scan_once(&system, chrono::Utc::now().timestamp_millis()) => result?,
                }
            }
        }
    }
}

async fn scan_once(system: &System, now: i64) -> Result<(), CacheHeartbeatError> {
    let candidates = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                Ok(entity::agent::Entity::find()
                    .filter(entity::agent::Column::Archived.eq(false))
                    .filter(entity::agent::Column::CacheHeartbeatInterval.gt(0))
                    .filter(entity::agent::Column::MaxCacheHeartbeatTime.gt(now))
                    .filter(entity::agent::Column::LastInferenceRequestTime.is_not_null())
                    .all(transaction)
                    .await?)
            })
            .await,
    )?;

    let mut in_flight = FuturesUnordered::new();
    for agent in candidates
        .into_iter()
        .filter(|agent| heartbeat_due(agent, now))
    {
        if in_flight.len() >= MAX_CONCURRENT_HEARTBEATS
            && let Some(result) = in_flight.next().await
        {
            result?;
        }
        in_flight.push(run_cache_heartbeat(system, agent.id));
    }
    while let Some(result) = in_flight.next().await {
        result?;
    }
    Ok(())
}

/// 只判断是否到期；Actor 状态和 inbox 有意不参与保活调度。
fn heartbeat_due(agent: &entity::agent::Model, now: i64) -> bool {
    if agent.archived
        || agent.cache_heartbeat_interval <= 0
        || agent.cache_heartbeat_minimal_context < 0
        || agent.context_size < agent.cache_heartbeat_minimal_context
        || agent.context_size < 0
    {
        return false;
    }
    if !agent
        .max_cache_heartbeat_time
        .is_some_and(|deadline| now < deadline)
    {
        return false;
    }
    let Some(last_inference) = agent.last_inference_request_time else {
        return false;
    };
    let Some(interval) = agent.cache_heartbeat_interval.checked_mul(60_000) else {
        return false;
    };
    let last_activity = agent
        .last_cache_heartbeat_time
        .map_or(last_inference, |heartbeat| heartbeat.max(last_inference));
    now.saturating_sub(last_activity) >= interval
}

async fn run_cache_heartbeat(system: &System, agent_id: String) -> Result<(), CacheHeartbeatError> {
    // 有界并发会让候选排队；实际认领时必须重新获取时间并复查截止时间。
    let now = chrono::Utc::now().timestamp_millis();
    let Some((agent, messages)) = claim_cache_heartbeat(system, &agent_id, now).await? else {
        return Ok(());
    };
    let provider_id = agent.provider_id.clone();
    let model_id = agent.model_id.clone();
    let parameter = create_request_parameter_bundle(
        agent,
        messages,
        system.provider_store(),
        Some(HEARTBEAT_MAX_TOKENS),
    )
    .await;
    let mut parameter = match parameter {
        Ok(parameter) => parameter,
        Err(error) => {
            tracing::warn!(agent_id, error = %error, "failed to prepare cache heartbeat parameters");
            return Ok(());
        }
    };
    parameter.messages = match complete_heartbeat_history(parameter.messages) {
        Ok(Some(messages)) => messages,
        Ok(None) => return Ok(()),
        Err(error) => {
            tracing::warn!(agent_id, error, "invalid cache heartbeat history");
            return Ok(());
        }
    };
    let request = provider::create_stream_request(parameter, system.provider_store()).await;
    let mut request = match request {
        Ok(request) => request,
        Err(error) => {
            tracing::warn!(agent_id, error = %error, "failed to create cache heartbeat request");
            return Ok(());
        }
    };

    loop {
        match request.next().await {
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                tracing::warn!(agent_id, error = %error, "cache heartbeat response stream failed");
                return Ok(());
            }
            None => break,
        }
    }
    let response = match request.into_response() {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(agent_id, error = %error, "cache heartbeat response is incomplete");
            return Ok(());
        }
    };
    system
        .record_usage_statistics(&provider_id, &model_id, &response.usage)
        .await?;
    tracing::debug!(agent_id, "cache heartbeat completed");
    Ok(())
}

/// 在短事务内重新检查并认领一次心跳，同时取得一致的历史快照。
async fn claim_cache_heartbeat(
    system: &System,
    agent_id: &str,
    now: i64,
) -> Result<
    Option<(
        entity::agent::Model,
        Vec<(
            entity::agent_message::Model,
            Vec<entity::agent_message_media::Model>,
        )>,
    )>,
    CacheHeartbeatError,
> {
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
    let input = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let Some(agent) =
                    entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                        .one(transaction)
                        .await?
                else {
                    return Ok(None);
                };
                if !heartbeat_due(&agent, now) {
                    return Ok(None);
                }

                let mut messages = entity::agent_message::Entity::find()
                    .filter(
                        entity::agent_message::Column::AgentId
                            .eq(agent_id_for_transaction.as_str()),
                    )
                    .order_by_asc(entity::agent_message::Column::Id)
                    .find_with_related(entity::agent_message_media::Entity)
                    .all(transaction)
                    .await?;
                for (_, media) in &mut messages {
                    media.sort_by_key(|media| media.position);
                }
                let can_prepare_history = messages.last().is_some_and(|(message, _)| {
                    matches!(
                        AbstractMessageType::from_string(&message.message_type),
                        Some(
                            AbstractMessageType::Output
                                | AbstractMessageType::ToolCall
                                | AbstractMessageType::ToolResult
                                | AbstractMessageType::User
                        )
                    )
                });
                if !can_prepare_history {
                    return Ok(None);
                }

                let agent = entity::agent::ActiveModel {
                    id: Set(agent.id),
                    last_cache_heartbeat_time: Set(Some(now)),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok(Some((agent, messages)))
            })
            .await,
    )?;

    if let Some((agent, _)) = &input {
        system.server_event_hub().publish(ServerEvent::AgentUpdate {
            agent: agent.clone().into(),
        });
    }
    Ok(input)
}

/// 按保活规则补齐或替换临时消息；Cot/System/空历史返回 None 并跳过。
fn complete_heartbeat_history(
    messages: Vec<AbstractMessage>,
) -> Result<Option<Vec<AbstractMessage>>, String> {
    fn dummy_user() -> AbstractMessage {
        AbstractMessage::User(AbstractUserMessage {
            text: HEARTBEAT_PROMPT.to_owned(),
            media_list: Vec::new(),
        })
    }

    fn dummy_tool_result(id: String) -> AbstractMessage {
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id,
            text: DUMMY_TOOL_RESULT.to_owned(),
            media_list: Vec::new(),
        })
    }

    fn flush_pending(pending: &mut VecDeque<String>, completed: &mut Vec<AbstractMessage>) {
        for id in pending.drain(..) {
            completed.push(dummy_tool_result(id));
        }
    }

    let ends_with_user = match messages.last() {
        Some(AbstractMessage::User(_)) => true,
        Some(AbstractMessage::Cot(_) | AbstractMessage::System(_)) | None => return Ok(None),
        _ => false,
    };

    let mut completed = Vec::with_capacity(messages.len() + 1);
    let mut pending = VecDeque::new();
    let mut receiving_tool_results = false;
    for message in messages {
        match &message {
            AbstractMessage::System(_) | AbstractMessage::User(_) => {
                flush_pending(&mut pending, &mut completed);
            }
            AbstractMessage::Cot(_) | AbstractMessage::Output(_)
                if receiving_tool_results && !pending.is_empty() =>
            {
                // 结果接收中途不能插入 assistant 内容；先把当前调用组补完整。
                flush_pending(&mut pending, &mut completed);
            }
            AbstractMessage::Cot(_) | AbstractMessage::Output(_) => {}
            AbstractMessage::ToolCall(call) => {
                if receiving_tool_results && !pending.is_empty() {
                    flush_pending(&mut pending, &mut completed);
                }
                receiving_tool_results = false;
                pending.push_back(call.id.clone());
            }
            AbstractMessage::ToolResult(result) => {
                let Some(position) = pending.iter().position(|id| id == &result.id) else {
                    return Err(format!(
                        "cache heartbeat history: ToolResult {:?} has no pending ToolCall",
                        result.id
                    ));
                };
                // 真实结果之前仍有缺失调用时，先补前面的 dummy，再保留真实结果。
                for _ in 0..position {
                    let id = pending.pop_front().expect("position must be in bounds");
                    completed.push(dummy_tool_result(id));
                }
                let expected = pending.pop_front().expect("position must be in bounds");
                debug_assert_eq!(expected, result.id);
                receiving_tool_results = true;
            }
        }
        completed.push(message);
    }
    flush_pending(&mut pending, &mut completed);
    if ends_with_user {
        let mut replaced = 0;
        for message in completed.iter_mut().rev() {
            if !matches!(message, AbstractMessage::User(_)) {
                break;
            }
            *message = dummy_user();
            replaced += 1;
        }
        debug_assert!(replaced > 0);
    } else {
        completed.push(dummy_user());
    }
    Ok(Some(completed))
}
