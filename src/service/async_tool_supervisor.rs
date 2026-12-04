//! 不变量：
//! 在 async_tool_execution 里有记录的情况下，如果 inbox 或 message 里有工具结果，则该异步工具必定已结束运行；
//! 若 inbox 和 message 里没有工具结果，则该异步工具必定处于运行状态，此时可以通过 async_tool_execution_id 访问该工具执行任务。
//!
//! 该不变量由启动时恢复步骤和异步工具执行逻辑共同担保。
//!
//! 异步工具调用的生命周期：
//! 1. Agent Actor 在记录 async_tool_execution 后将工具调用交给 AsyncToolSupervisor
//! 2. AsyncToolSupervisor 发布 AsyncToolExecStarted 事件
//! 3. AsyncToolSupervisor 开始执行工具
//!   3.1. 工具自身执行结束，成功或失败，投递 inbox 并发布 AsyncToolExecFinished 事件
//!   3.2. 用户手动取消工具，投递 inbox 并发布 AsyncToolExecFinished 事件
//!   3.3. shutdown，不投递 inbox 也不发布 AsyncToolExecFinished 事件，不变量由 recover 担保
//! 4. Agent Actor 在下一轮循环中将 inbox 中的工具调用结果迁移至 message

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

use futures_util::future::BoxFuture;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, TransactionError};
use thiserror::Error;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::{
        agent_event_hub::AgentEvent,
        persistence::{derived::AsyncToolCallInfo, entity},
        prompt,
        tool_store::{ToolExecResult, tool_title},
    },
    system::message_agent::MessageAgentError,
    types::{AbstractMedia, AbstractUserMessage},
};

struct RunningAsyncTool {
    cancellation: CancellationToken,
    task: JoinHandle<()>,
}

pub struct AsyncToolSupervisor {
    system: System,
    map: Arc<Mutex<HashMap<String, RunningAsyncTool>>>,
}

impl AsyncToolSupervisor {
    pub fn new(system: System) -> Self {
        Self {
            system,
            map: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 接收并开始执行一个异步工具调用。
    ///
    /// 开始之前发布 AsyncToolExecStarted 事件，完成后先投递结果再发布 AsyncToolExecFinished 事件。
    pub async fn accept_async_tool_call(
        &self,
        tool_title: String,
        async_tool_execution_id: String,
        cancellation: CancellationToken,
        task: BoxFuture<'static, ToolExecResult>,
    ) -> Result<(), AcceptAsyncToolCallError> {
        let info = self.load_async_tool_call(&async_tool_execution_id).await?;
        if self.has_result(&info).await? {
            return Err(AcceptAsyncToolCallError::ExecutionAlreadyFinished {
                async_tool_execution_id,
            });
        }

        // start barrier 保证 map 先可查询，再允许 Started 事件和工具副作用发生。
        let (start_sender, start_receiver) = tokio::sync::oneshot::channel();
        let mut map = self.lock_map();
        if map.contains_key(&async_tool_execution_id) {
            return Err(AcceptAsyncToolCallError::ExecutionAlreadyRunning {
                async_tool_execution_id,
            });
        }
        let id = async_tool_execution_id.clone();
        let task_map = self.map.clone();
        let task_system = self.system.clone();
        let task_info = info.clone();
        let task = tokio::spawn(async move {
            if start_receiver.await.is_err() {
                return;
            }
            if let Err(error) = task_system
                .agent_event_hub()
                .publish(
                    &task_info.agent_id,
                    AgentEvent::AsyncToolExecStarted {
                        async_tool_info: task_info.clone(),
                    },
                )
                .await
            {
                fatal_task_error(&task_system, &id, "publish start event", &error);
                return;
            }

            let (text, media_list) = match task.await {
                Some(Ok(result)) => (
                    format_tool_result(&task_info, Some(tool_title.as_str()), &result.text),
                    result.media_list,
                ),
                Some(Err(error)) => (
                    format_tool_error(&task_info, Some(tool_title.as_str()), &error),
                    Vec::new(),
                ),
                None => (
                    format_cancelled_result(&task_info, Some(tool_title.as_str())),
                    Vec::new(),
                ),
            };
            let previews = vec![None; media_list.len()];
            if let Err(error) = task_system
                .deliver_async_tool_result(
                    &task_info.agent_id,
                    AbstractUserMessage { text, media_list },
                    previews,
                    id.clone(),
                )
                .await
            {
                fatal_task_error(&task_system, &id, "deliver result", &error);
                return;
            }
            task_map
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&id);
        });
        map.insert(
            async_tool_execution_id.clone(),
            RunningAsyncTool { cancellation, task },
        );
        drop(map);
        let _ = start_sender.send(());
        Ok(())
    }

    /// shutdown 不区分 safe 或 immediate：中止任务，不投递结果，由下次启动的 recover 修复。
    /// 等待 Tokio 任务退出可以避免其在数据库关闭后继续访问 System。
    pub async fn shutdown(&self) {
        let tasks: Vec<_> = self.lock_map().drain().map(|(_, task)| task).collect();
        for task in &tasks {
            // 不 cancel CancellationToken：取消令牌表示用户取消，会正常投递取消结果。
            task.task.abort();
        }
        for task in tasks {
            if let Err(error) = task.task.await
                && !error.is_cancelled()
            {
                tracing::error!(%error, "async tool supervisor task failed during shutdown");
            }
        }
    }

    /// 对每一个尚无最终结果的异步执行，向对应 Agent 投递一条中断说明。
    pub async fn recover(&self) -> Result<(), RecoverError> {
        for info in self.load_active_async_tool_calls(None).await? {
            let media_list: Vec<AbstractMedia> = Vec::new();
            self.system
                .deliver_async_tool_result(
                    &info.agent_id,
                    AbstractUserMessage {
                        text: format_recovered_result(&info),
                        media_list,
                    },
                    Vec::new(),
                    info.async_tool_execution_id,
                )
                .await?;
        }
        Ok(())
    }

    /// 获取指定 Agent 的每一个尚未产生最终结果的异步任务。
    pub async fn get_async_tool_executions(
        &self,
        agent_id: &str,
    ) -> Result<Vec<AsyncToolCallInfo>, GetAsyncToolExecutionsError> {
        Ok(self.load_active_async_tool_calls(Some(agent_id)).await?)
    }

    /// 通过工具自己的取消令牌取消指定任务，并等待取消结果完成投递。
    pub async fn kill_async_tool_execution(
        &self,
        async_tool_execution_id: &str,
    ) -> Result<(), KillAsyncToolExecutionError> {
        let task = self
            .lock_map()
            .remove(async_tool_execution_id)
            .ok_or_else(|| KillAsyncToolExecutionError::ExecutionNotRunning {
                async_tool_execution_id: async_tool_execution_id.to_owned(),
            })?;
        task.cancellation.cancel();
        task.task
            .await
            .map_err(|error| KillAsyncToolExecutionError::ExecutionTaskFailed {
                async_tool_execution_id: async_tool_execution_id.to_owned(),
                reason: error.to_string(),
            })
    }

    async fn load_async_tool_call(
        &self,
        async_tool_execution_id: &str,
    ) -> Result<AsyncToolCallInfo, LoadAsyncToolCallError> {
        let id = async_tool_execution_id.to_owned();
        flatten_transaction(
            self.system
                .persistence()
                .transaction(async |transaction| {
                    let execution = entity::async_tool_execution::Entity::find_by_id(id.as_str())
                        .one(transaction)
                        .await?
                        .ok_or_else(|| LoadAsyncToolCallError::ExecutionNotFound {
                            async_tool_execution_id: id.clone(),
                        })?;
                    Ok(load_info(transaction, execution).await?)
                })
                .await,
        )
    }

    async fn has_result(&self, info: &AsyncToolCallInfo) -> Result<bool, HasAsyncToolResultError> {
        let id = info.async_tool_execution_id.clone();
        flatten_transaction(
            self.system
                .persistence()
                .transaction(async |transaction| has_result(transaction, &id).await)
                .await,
        )
    }

    async fn load_active_async_tool_calls(
        &self,
        agent_id: Option<&str>,
    ) -> Result<Vec<AsyncToolCallInfo>, LoadActiveAsyncToolCallsError> {
        let agent_id = agent_id.map(str::to_owned);
        flatten_transaction(
            self.system
                .persistence()
                .transaction(async |transaction| {
                    let mut query = entity::async_tool_execution::Entity::find();
                    if let Some(agent_id) = &agent_id {
                        query = query.filter(
                            entity::async_tool_execution::Column::AgentId.eq(agent_id.as_str()),
                        );
                    }
                    let executions = query.all(transaction).await?;
                    let mut active = Vec::new();
                    for execution in executions {
                        if has_result(transaction, &execution.id).await? {
                            continue;
                        }
                        active.push(load_info(transaction, execution).await?);
                    }
                    Ok(active)
                })
                .await,
        )
    }

    fn lock_map(&self) -> MutexGuard<'_, HashMap<String, RunningAsyncTool>> {
        self.map.lock().unwrap_or_else(|error| error.into_inner())
    }
}

async fn has_result(
    transaction: &DatabaseTransaction,
    async_tool_execution_id: &str,
) -> Result<bool, HasAsyncToolResultError> {
    let message = entity::agent_message::Entity::find()
        .filter(entity::agent_message::Column::AsyncToolExecutionId.eq(async_tool_execution_id))
        .one(transaction)
        .await?;
    if message.is_some() {
        return Ok(true);
    }
    let inbox = entity::agent_inbox::Entity::find()
        .filter(entity::agent_inbox::Column::AsyncToolExecutionId.eq(async_tool_execution_id))
        .one(transaction)
        .await?;
    Ok(inbox.is_some())
}

async fn load_info(
    transaction: &DatabaseTransaction,
    execution: entity::async_tool_execution::Model,
) -> Result<AsyncToolCallInfo, LoadAsyncToolCallInfoError> {
    let tool_execution =
        entity::tool_execution::Entity::find_by_id(execution.tool_execution_id.as_str())
            .filter(entity::tool_execution::Column::AgentId.eq(execution.agent_id.as_str()))
            .one(transaction)
            .await?
            .ok_or_else(|| {
                LoadAsyncToolCallInfoError::InvariantViolated(format!(
                    "async tool execution {} has no matching tool execution",
                    execution.id
                ))
            })?;
    let call = entity::agent_message::Entity::find_by_id(tool_execution.message_id)
        .filter(entity::agent_message::Column::AgentId.eq(execution.agent_id.as_str()))
        .one(transaction)
        .await?
        .ok_or_else(|| {
            LoadAsyncToolCallInfoError::InvariantViolated(format!(
                "async tool execution {} has no call message",
                execution.id
            ))
        })?;
    let tool_name = call.tool_name.ok_or_else(|| {
        LoadAsyncToolCallInfoError::InvariantViolated(format!(
            "tool call message {} has no tool name",
            call.id
        ))
    })?;
    let tool_parameter = call.tool_arguments.ok_or_else(|| {
        LoadAsyncToolCallInfoError::InvariantViolated(format!(
            "tool call message {} has no arguments",
            call.id
        ))
    })?;
    Ok(AsyncToolCallInfo {
        async_tool_execution_id: execution.id,
        tool_execution_id: execution.tool_execution_id,
        agent_id: execution.agent_id,
        call_message_id: call.id,
        tool_name,
        tool_parameter,
    })
}

fn format_tool_result(info: &AsyncToolCallInfo, title: Option<&str>, result: &str) -> String {
    prompt::fill_user_async(&prompt::fill_tool_success(&info.tool_name, title, result))
}

fn format_tool_error(info: &AsyncToolCallInfo, title: Option<&str>, error: &str) -> String {
    prompt::fill_user_async(&prompt::fill_tool_error(&info.tool_name, title, error))
}

fn format_cancelled_result(info: &AsyncToolCallInfo, title: Option<&str>) -> String {
    prompt::fill_user_async(&prompt::fill_tool_cancel(&info.tool_name, title))
}

fn format_recovered_result(info: &AsyncToolCallInfo) -> String {
    let title = serde_json::from_str::<serde_json::Value>(&info.tool_parameter)
        .ok()
        .as_ref()
        .and_then(tool_title);
    format_tool_error(
        info,
        title.as_deref(),
        "异步工具执行异常、被中断、失败或被取消，结果未知，副作用未知。",
    )
}

fn fatal_task_error(
    system: &System,
    async_tool_execution_id: &str,
    operation: &str,
    error: &dyn std::fmt::Display,
) {
    tracing::error!(%async_tool_execution_id, %operation, %error, "async tool supervision failed");
    system.request_immediate_shutdown();
}

fn flatten_transaction<T, E>(result: Result<T, TransactionError<E>>) -> Result<T, E>
where
    E: From<sea_orm::DbErr>,
{
    match result {
        Ok(value) => Ok(value),
        Err(TransactionError::Connection(error)) => Err(error.into()),
        Err(TransactionError::Transaction(error)) => Err(error),
    }
}

#[derive(Error, Debug)]
pub enum AcceptAsyncToolCallError {
    #[error("async tool execution {async_tool_execution_id} is already running")]
    ExecutionAlreadyRunning { async_tool_execution_id: String },
    #[error("async tool execution {async_tool_execution_id} has already finished")]
    ExecutionAlreadyFinished { async_tool_execution_id: String },
    #[error(transparent)]
    LoadAsyncToolCall(#[from] LoadAsyncToolCallError),
    #[error(transparent)]
    HasResult(#[from] HasAsyncToolResultError),
}

#[derive(Error, Debug)]
pub enum RecoverError {
    #[error(transparent)]
    LoadActiveAsyncToolCalls(#[from] LoadActiveAsyncToolCallsError),
    #[error(transparent)]
    DeliverResult(#[from] MessageAgentError),
}

#[derive(Error, Debug)]
pub enum GetAsyncToolExecutionsError {
    #[error(transparent)]
    LoadActiveAsyncToolCalls(#[from] LoadActiveAsyncToolCallsError),
}

#[derive(Error, Debug)]
pub enum KillAsyncToolExecutionError {
    #[error("async tool execution {async_tool_execution_id} is not running in this process")]
    ExecutionNotRunning { async_tool_execution_id: String },
    #[error("async tool execution {async_tool_execution_id} failed: {reason}")]
    ExecutionTaskFailed {
        async_tool_execution_id: String,
        reason: String,
    },
}

#[derive(Error, Debug)]
pub enum LoadAsyncToolCallError {
    #[error("async tool execution {async_tool_execution_id} does not exist")]
    ExecutionNotFound { async_tool_execution_id: String },
    #[error(transparent)]
    LoadInfo(#[from] LoadAsyncToolCallInfoError),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum HasAsyncToolResultError {
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum LoadActiveAsyncToolCallsError {
    #[error(transparent)]
    HasResult(#[from] HasAsyncToolResultError),
    #[error(transparent)]
    LoadInfo(#[from] LoadAsyncToolCallInfoError),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum LoadAsyncToolCallInfoError {
    #[error("async tool invariant violated: {0}")]
    InvariantViolated(String),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}
