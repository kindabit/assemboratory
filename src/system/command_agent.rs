use sea_orm::{EntityTrait, TransactionError};
use thiserror::Error;

use crate::{
    service::{
        agent_command_hub::{AgentCommand, PushError},
        persistence::entity,
    },
    system::{System, SystemLockRequest},
};

impl System {
    /// 向指定 Agent 发送一条指令
    ///
    /// 该 Agent 的 Actor 必须处于运行状态
    pub async fn command_agent(
        &self,
        agent_id: &str,
        agent_command: AgentCommand,
    ) -> Result<(), CommandAgentError> {
        // 保证 actor_running 校验与命令入队之间，Actor 不会退出且 Agent 不会被删除。
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::AgentCommandHub {
                    agent_id: agent_id.to_owned(),
                },
            ])
            .await;

        let agent_id_for_transaction = agent_id.to_owned();
        self.persistence
            .transaction(async |transaction| {
                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| CommandAgentError::AgentNotFound {
                        agent_id: agent_id_for_transaction.clone(),
                    })?;
                if !agent.actor_running {
                    return Err(CommandAgentError::AgentNotRunning {
                        agent_id: agent_id_for_transaction.clone(),
                    });
                }
                Ok(())
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    CommandAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.agent_command_hub.push(agent_id, agent_command).await?;
        Ok(())
    }

    /// 用户手动取消异步工具；与 Actor 的 Pause/Stop 命令完全独立。
    pub async fn cancel_async_tool_execution(
        &self,
        agent_id: &str,
        async_tool_execution_id: &str,
    ) -> Result<(), CancelAsyncToolExecutionError> {
        let executions = self
            .async_tool_supervisor()
            .get_async_tool_executions(agent_id)
            .await?;
        if !executions
            .iter()
            .any(|execution| execution.async_tool_execution_id == async_tool_execution_id)
        {
            return Err(CancelAsyncToolExecutionError::AsyncToolNotRunning {
                agent_id: agent_id.to_owned(),
                async_tool_execution_id: async_tool_execution_id.to_owned(),
            });
        }
        self.async_tool_supervisor()
            .kill_async_tool_execution(async_tool_execution_id)
            .await?;
        Ok(())
    }
}

#[derive(Error, Debug)]
pub enum CommandAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} has no running actor")]
    AgentNotRunning { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToPushAgentCommand(#[from] PushError),
}

#[derive(Error, Debug)]
pub enum CancelAsyncToolExecutionError {
    #[error("async tool execution {async_tool_execution_id} is not running for agent {agent_id}")]
    AsyncToolNotRunning {
        agent_id: String,
        async_tool_execution_id: String,
    },
    #[error(transparent)]
    GetAsyncToolExecutions(
        #[from] crate::service::async_tool_supervisor::GetAsyncToolExecutionsError,
    ),
    #[error(transparent)]
    KillAsyncToolExecution(
        #[from] crate::service::async_tool_supervisor::KillAsyncToolExecutionError,
    ),
}

#[cfg(test)]
mod tests {
    use sea_orm::{ActiveModelTrait, ActiveValue::Set};

    use super::CommandAgentError;
    use crate::{
        service::{
            agent_actor::AgentActorState,
            agent_command_hub::AgentCommand,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
    };

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("command_agent.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    async fn insert_agent(
        system: &System,
        id: &str,
        actor_running: bool,
        actor_state: AgentActorState,
    ) {
        let id = id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(id.clone()),
                    parent_id: Set(None),
                    name: Set("test agent".to_owned()),
                    session_id: Set("test-session".to_owned()),
                    provider_id: Set("unused".to_owned()),
                    model_id: Set("unused".to_owned()),
                    format: Set(Format::OpenAIChatCompletions.to_string()),
                    preset: Set(Preset::Off.to_string()),
                    network_parameter: Set(serde_json::json!({
                        "connection_timeout": 1000,
                        "streaming_first_token_timeout": 1000,
                        "streaming_sse_timeout": 1000,
                        "non_streaming_response_timeout": 1000
                    })),
                    network_error_retry: Set(0),
                    server_error_retry: Set(0),
                    malformed_output_retry: Set(0),
                    context_size: Set(0),
                    latest_tps: Set(0),
                    latest_cache_hit_rate: Set(0.0),
                    cache_heartbeat_interval: Set(0),
                    cache_heartbeat_minimal_context: Set(0),
                    last_inference_request_time: Set(None),
                    last_cache_heartbeat_time: Set(None),
                    max_cache_heartbeat_time: Set(None),
                    initial_tools: Set(serde_json::json!([])),
                    cwd: Set(std::env::current_dir()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()),
                    auto_mode: Set(false),
                    key_ref: Set("unused".to_owned()),
                    actor_running: Set(actor_running),
                    archived: Set(false),
                    actor_state: Set(actor_state.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
        system.agent_command_hub().create_queue(&id).await.unwrap();
    }

    #[tokio::test]
    async fn command_agent_pushes_commands_for_online_actor() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "paused", true, AgentActorState::Paused).await;

        let commands = [
            AgentCommand::Pause,
            AgentCommand::Stop,
            AgentCommand::Resume,
        ];
        let expected = std::collections::VecDeque::from(commands);
        for command in commands {
            system.command_agent("paused", command).await.unwrap();
        }

        let queue = system.agent_command_hub().queue("paused").await.unwrap();
        assert_eq!(queue.try_recv().await, expected);
    }

    #[tokio::test]
    async fn command_agent_rejects_missing_and_offline_agents() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "offline", false, AgentActorState::NoActor).await;

        assert!(matches!(
            system.command_agent("missing", AgentCommand::Pause).await,
            Err(CommandAgentError::AgentNotFound { agent_id }) if agent_id == "missing"
        ));
        assert!(matches!(
            system.command_agent("offline", AgentCommand::Resume).await,
            Err(CommandAgentError::AgentNotRunning { agent_id }) if agent_id == "offline"
        ));

        let queue = system.agent_command_hub().queue("offline").await.unwrap();
        assert!(queue.try_recv().await.is_empty());
    }
}
