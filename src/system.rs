pub mod accepted_request;
pub mod agent;
pub mod agent_preset;
pub mod blob;
pub mod command_agent;
pub mod listen_agent_event;
pub mod listen_server_event;
pub mod message_agent;
pub mod provider;
pub mod server_directory;
pub mod tool_interaction;
pub mod usage_statistics;

use std::sync::{Arc, OnceLock};

use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, TransactionError};
use thiserror::Error;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;

use crate::{
    service::{
        agent_actor::{AgentActorState, SpawnAgentActorError, spawn_agent_actor},
        agent_command_hub::{AgentCommandHub, CreateQueueError},
        agent_event_hub::{AgentEventHub, CreateTopicError},
        async_tool_supervisor::{self, AsyncToolSupervisor},
        cache_heartbeat::CacheHeartbeatService,
        persistence::{self, Persistence, entity},
        provider_store::{self, ProviderStore},
        server_event_hub::ServerEventHub,
        tool_store::{self, ToolStore},
    },
    types::LockRegistry,
};

#[derive(Clone)]
pub struct System {
    locks: SystemLocks,

    persistence: Persistence,

    tool_store: Arc<ToolStore>,

    /// 启动时先创建 System，再把持有 System clone 的监管器装入同一个共享单元。
    async_tool_supervisor: Arc<OnceLock<AsyncToolSupervisor>>,

    provider_store: Arc<ProviderStore>,

    agent_command_hub: Arc<AgentCommandHub>,

    agent_event_hub: Arc<AgentEventHub>,

    server_event_hub: Arc<ServerEventHub>,

    cache_heartbeat: Arc<CacheHeartbeatService>,

    /// 内部致命错误通过它请求进程入口立即关闭，不直接清理 System。
    immediate_shutdown_signal: CancellationToken,

    /// Actor 达到安全状态后，通过它通知入口可以执行 EOF 等安全关闭流程。
    safe_shutdown_signal: CancellationToken,

    /// 锁覆盖整个清理过程，布尔值记录清理是否已经完成。
    shutdown_complete: Arc<Mutex<bool>>,
}

const SAFE_SHUTDOWN_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

impl System {
    pub async fn new(database_url: &str) -> Result<Self, NewError> {
        let persistence = persistence::create_persistence(database_url)
            .await
            .map_err(NewError::FailToCreatePersistenceHandle)?;
        // 单元测试注入空配置，避免读取开发者的 mcp.json 或访问真实网络。
        let mcp_config_path = if cfg!(test) {
            None
        } else {
            Some(std::path::Path::new("mcp.json"))
        };
        let tool_store = tool_store::create_tool_store(mcp_config_path)
            .await
            .map_err(NewError::FailToCreateToolStore)?;
        let system = Self {
            locks: SystemLocks::new(),
            persistence,
            tool_store: Arc::new(tool_store),
            async_tool_supervisor: Arc::new(OnceLock::new()),
            provider_store: Arc::new(provider_store::create_provider_store()),
            agent_command_hub: Arc::new(AgentCommandHub::new()),
            agent_event_hub: Arc::new(AgentEventHub::new()),
            server_event_hub: Arc::new(ServerEventHub::new()),
            cache_heartbeat: Arc::new(CacheHeartbeatService::new()),
            immediate_shutdown_signal: CancellationToken::new(),
            safe_shutdown_signal: CancellationToken::new(),
            shutdown_complete: Arc::new(Mutex::new(false)),
        };
        assert!(
            system
                .async_tool_supervisor
                .set(AsyncToolSupervisor::new(system.clone()))
                .is_ok(),
            "async tool supervisor must only be initialized once"
        );
        let agents = system
            .persistence
            .transaction(async |transaction| entity::agent::Entity::find().all(transaction).await)
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    NewError::FailToLoadAgents(error)
                }
            })?;

        // 在任何 Actor 产生副作用之前，先验证所有持久化状态。
        for agent in &agents {
            let state = AgentActorState::from_string(&agent.actor_state).unwrap_or_else(|| {
                panic!(
                    "agent {} has invalid actor state {}",
                    agent.id, agent.actor_state
                )
            });
            assert!(
                agent.actor_running == (state != AgentActorState::NoActor),
                "agent {} has inconsistent actor_running={} and actor_state={}",
                agent.id,
                agent.actor_running,
                agent.actor_state
            );
            if agent.archived {
                assert!(
                    !agent.actor_running && state == AgentActorState::NoActor,
                    "archived agent {} must have actor_running=false and actor_state=NoActor",
                    agent.id
                );
            }
        }

        // Hub 在进程重启后是完全易失的；无论 Agent 是否在线都先重建配套设施。
        for agent in &agents {
            system
                .agent_event_hub
                .create_topic(&agent.id)
                .await
                .map_err(NewError::FailToCreateAgentEventTopic)?;
            system
                .agent_command_hub
                .create_queue(&agent.id)
                .await
                .map_err(NewError::FailToCreateAgentCommandQueue)?;
        }

        let agents_to_recover: Vec<_> = agents
            .into_iter()
            .filter(|agent| {
                !agent.archived
                    && agent.actor_running
                    && agent.actor_state != AgentActorState::NoActor.to_string()
            })
            .collect();
        let agent_ids: Vec<_> = agents_to_recover
            .iter()
            .map(|agent| agent.id.clone())
            .collect();
        if !agent_ids.is_empty() {
            // 启动恢复不需要抢占；先清除所有待恢复 Agent 的旧错误，再启动任何 Actor。
            system
                .persistence
                .transaction(async |transaction| {
                    entity::agent::Entity::update_many()
                        .set(entity::agent::ActiveModel {
                            error: Set(None),
                            ..Default::default()
                        })
                        .filter(entity::agent::Column::Id.is_in(agent_ids))
                        .exec(transaction)
                        .await
                })
                .await
                .map_err(|error| match error {
                    TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                        NewError::FailToClearAgentError(error)
                    }
                })?;
        }

        // 先为上次 shutdown 中止的异步工具补齐结果，再恢复常规 Actor。
        system
            .async_tool_supervisor()
            .recover()
            .await
            .map_err(NewError::FailToRecoverAsyncTools)?;
        for agent in agents_to_recover {
            spawn_agent_actor(system.clone(), agent.id).map_err(NewError::FailToSpawnAgentActor)?;
        }
        system.cache_heartbeat.start(system.clone()).await;
        Ok(system)
    }

    pub(crate) fn locks(&self) -> &SystemLocks {
        &self.locks
    }

    pub(crate) fn persistence(&self) -> &Persistence {
        &self.persistence
    }

    pub(crate) fn tool_store(&self) -> &ToolStore {
        &self.tool_store
    }

    pub(crate) fn async_tool_supervisor(&self) -> &AsyncToolSupervisor {
        self.async_tool_supervisor
            .get()
            .expect("async tool supervisor is initialized during System::new")
    }

    pub(crate) fn provider_store(&self) -> &ProviderStore {
        &self.provider_store
    }

    pub(crate) fn agent_command_hub(&self) -> &AgentCommandHub {
        &self.agent_command_hub
    }

    pub(crate) fn agent_event_hub(&self) -> &AgentEventHub {
        &self.agent_event_hub
    }

    pub(crate) fn server_event_hub(&self) -> &ServerEventHub {
        &self.server_event_hub
    }

    pub(crate) fn request_immediate_shutdown(&self) {
        self.immediate_shutdown_signal.cancel();
    }

    /// 等待 System 内部发出立即关闭信号。
    ///
    /// 入口协调者应在收到信号后先关闭所有入口，再调用 [`System::shutdown`]。
    pub async fn wait_for_immediate_shutdown_signal(&self) {
        self.immediate_shutdown_signal.cancelled().await;
    }

    /// 等待 Actor 达到安全关闭状态。
    ///
    /// 只有启动 [`System::run_safe_shutdown_polling`] 后才会收到这个信号。
    pub async fn wait_for_safe_shutdown_signal(&self) {
        self.safe_shutdown_signal.cancelled().await;
    }

    /// 轮询 Actor 状态，直到不再存在 Running、Pausing 或 Stopping 的在线 Actor。
    ///
    /// 调用前必须关闭所有可能产生新 Actor 工作的入口。Paused 和 Stopped 是在线但安全的
    /// 状态；Running Actor 可以进入 NoActor，也可以响应已有命令进入 Paused 或 Stopped。
    /// 数据库检查失败会转为立即关闭信号，避免入口永久等待。
    pub async fn run_safe_shutdown_polling(&self) {
        // 交互只存在于内存：先让所有等待交互的 Actor 拿到 Error，它们会按异常失败流程请求立即关闭。
        self.tool_store().abort_interactions().await;
        loop {
            match self.has_active_actors().await {
                Ok(true) => tokio::time::sleep(SAFE_SHUTDOWN_POLL_INTERVAL).await,
                Ok(false) => {
                    self.safe_shutdown_signal.cancel();
                    return;
                }
                Err(error) => {
                    tracing::error!(%error, "failed to inspect actors during safe shutdown");
                    self.request_immediate_shutdown();
                    return;
                }
            }
        }
    }

    async fn has_active_actors(&self) -> Result<bool, sea_orm::DbErr> {
        let result = self
            .persistence
            .transaction(async |transaction| {
                entity::agent::Entity::find()
                    .filter(entity::agent::Column::ActorRunning.eq(true))
                    .filter(entity::agent::Column::ActorState.is_in([
                        AgentActorState::Running.to_string(),
                        AgentActorState::Pausing.to_string(),
                        AgentActorState::Stopping.to_string(),
                    ]))
                    .one(transaction)
                    .await
                    .map(|agent| agent.is_some())
            })
            .await;
        match result {
            Ok(active) => Ok(active),
            Err(TransactionError::Connection(error) | TransactionError::Transaction(error)) => {
                Err(error)
            }
        }
    }

    /// 清理系统资源。调用方负责先关闭入口，并决定进程何时以及如何退出。
    ///
    /// 并发调用会等待同一次清理完成。
    pub async fn shutdown(&self) {
        let mut complete = self.shutdown_complete.lock().await;
        if *complete {
            return;
        }

        // 先取消并等待巡检，避免关闭数据库后仍有保活请求访问 System。
        self.cache_heartbeat.shutdown().await;
        // 撤回尚未结算的交互，避免等待交互的 Actor 在数据库关闭后继续访问 System。
        self.tool_store().abort_interactions().await;
        // 中止异步工具且不投递结果；其 Shell 进程树由工具 Future 的 Drop 清理。
        self.async_tool_supervisor().shutdown().await;
        self.tool_store().shutdown_mcp().await;
        self.agent_command_hub.clear_all().await;
        self.agent_event_hub.close_all().await;
        if let Err(error) = self.persistence.close().await {
            tracing::error!(error = %error, "failed to close database during shutdown");
        }

        *complete = true;
    }
}

/// 系统中的锁集合。
///
/// 克隆后仍引用同一组锁，可以移动进 `tokio::spawn` 创建的任务。
#[derive(Clone)]
pub struct SystemLocks {
    /// 确保 secret_store 模块内的函数调用与相关的数据库事务按正确顺序发生
    secret_store_transaction_lock: Arc<Mutex<()>>,

    /// per-agent 锁，协调单个 Agent 跨多事务的操作
    agent_transaction_locks: Arc<LockRegistry>,

    /// per-agent 锁，协调需要同时发起数据库事务和处理 Agent 命令的操作
    agent_command_hub_locks: Arc<LockRegistry>,

    /// per-agent 锁，协调需要同时发起数据库事务和发布 Agent 事件的操作
    agent_event_hub_locks: Arc<LockRegistry>,

    /// 确保服务器事件以及相关的数据库事务按照正确顺序发生
    server_event_hub_lock: Arc<Mutex<()>>,
}

impl SystemLocks {
    pub fn new() -> Self {
        Self {
            secret_store_transaction_lock: Arc::new(Mutex::new(())),
            agent_transaction_locks: Arc::new(LockRegistry::new()),
            agent_command_hub_locks: Arc::new(LockRegistry::new()),
            agent_event_hub_locks: Arc::new(LockRegistry::new()),
            server_event_hub_lock: Arc::new(Mutex::new(())),
        }
    }

    /// 按固定的全局顺序获取请求的锁，并返回持有这些锁的 guard。
    ///
    /// 每个操作应一次性申请整个临界区所需的所有锁。重复请求会被去重；
    /// 同类 per-agent 锁按 `agent_id` 排序。
    pub async fn acquire_locks(
        &self,
        requests: impl IntoIterator<Item = SystemLockRequest>,
    ) -> SystemLockGuards {
        let mut requests: Vec<_> = requests.into_iter().collect();
        requests.sort();
        requests.dedup();

        let mut guards = Vec::with_capacity(requests.len());
        for request in requests {
            let guard = match request {
                SystemLockRequest::SecretStoreTransaction => {
                    self.secret_store_transaction_lock
                        .clone()
                        .lock_owned()
                        .await
                }
                SystemLockRequest::AgentTransaction { agent_id } => {
                    self.agent_transaction_locks.lock(&agent_id).await
                }
                SystemLockRequest::AgentCommandHub { agent_id } => {
                    self.agent_command_hub_locks.lock(&agent_id).await
                }
                SystemLockRequest::AgentEventHub { agent_id } => {
                    self.agent_event_hub_locks.lock(&agent_id).await
                }
                SystemLockRequest::ServerEventHub => {
                    self.server_event_hub_lock.clone().lock_owned().await
                }
            };
            guards.push(guard);
        }

        SystemLockGuards { _guards: guards }
    }

    /// 删除指定 Agent 的全部 per-agent 锁对象。
    pub async fn remove_agent_locks(&self, agent_id: &str) {
        self.agent_transaction_locks.remove(agent_id).await;
        self.agent_command_hub_locks.remove(agent_id).await;
        self.agent_event_hub_locks.remove(agent_id).await;
    }
}

/// 一次锁获取操作持有的全部 guard。
#[must_use]
pub struct SystemLockGuards {
    _guards: Vec<OwnedMutexGuard<()>>,
}

/// 锁请求。变体的声明顺序就是全局加锁顺序。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SystemLockRequest {
    SecretStoreTransaction,
    AgentTransaction { agent_id: String },
    AgentCommandHub { agent_id: String },
    AgentEventHub { agent_id: String },
    ServerEventHub,
}

#[derive(Error, Debug)]
pub enum NewError {
    #[error(transparent)]
    FailToCreatePersistenceHandle(persistence::CreateHandleError),
    #[error(transparent)]
    FailToCreateToolStore(tool_store::CreateToolStoreError),
    #[error(transparent)]
    FailToLoadAgents(sea_orm::DbErr),
    #[error(transparent)]
    FailToClearAgentError(sea_orm::DbErr),
    #[error(transparent)]
    FailToRecoverAsyncTools(async_tool_supervisor::RecoverError),
    #[error(transparent)]
    FailToCreateAgentEventTopic(CreateTopicError),
    #[error(transparent)]
    FailToCreateAgentCommandQueue(CreateQueueError),
    #[error(transparent)]
    FailToSpawnAgentActor(SpawnAgentActorError),
}

#[cfg(test)]
mod tests {
    use std::panic::AssertUnwindSafe;

    use futures_util::FutureExt;
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};
    use tokio::sync::broadcast::error::TryRecvError;

    use super::{SAFE_SHUTDOWN_POLL_INTERVAL, System, SystemLockRequest, SystemLocks};
    use crate::service::{
        agent_actor::AgentActorState,
        agent_command_hub::AgentCommand,
        persistence::entity,
        provider_store::types::{Format, Preset},
    };

    #[tokio::test]
    async fn system_locks_can_be_acquired_in_a_spawned_task() {
        let locks = SystemLocks::new();
        let task_locks = locks.clone();

        tokio::spawn(async move {
            let _guards = task_locks
                .acquire_locks([
                    SystemLockRequest::ServerEventHub,
                    SystemLockRequest::AgentEventHub {
                        agent_id: "agent".to_owned(),
                    },
                    SystemLockRequest::AgentCommandHub {
                        agent_id: "agent".to_owned(),
                    },
                    SystemLockRequest::AgentTransaction {
                        agent_id: "agent".to_owned(),
                    },
                    SystemLockRequest::SecretStoreTransaction,
                ])
                .await;
        })
        .await
        .unwrap();
    }

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("system.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    async fn insert_agent(
        system: &System,
        id: &str,
        actor_running: bool,
        actor_state: AgentActorState,
        archived: bool,
    ) {
        let id = id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(id),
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
                    archived: Set(archived),
                    actor_state: Set(actor_state.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
    }

    async fn stored_agent(system: &System, id: &str) -> entity::agent::Model {
        let id = id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::Entity::find_by_id(id).one(transaction).await
            })
            .await
            .unwrap()
            .unwrap()
    }

    async fn wait_for_no_actor(system: &System, id: &str) {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let agent = stored_agent(system, id).await;
                if !agent.actor_running && agent.actor_state == AgentActorState::NoActor.to_string()
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn shutdown_closes_agent_topics_and_database() {
        let directory = tempfile::tempdir().unwrap();
        let url = database_url(&directory);
        let system = System::new(&url).await.unwrap();
        insert_agent(&system, "offline", false, AgentActorState::NoActor, false).await;
        system
            .agent_event_hub()
            .create_topic("offline")
            .await
            .unwrap();
        let mut agent_events = system.agent_event_hub().subscribe("offline").await.unwrap();

        system.shutdown().await;
        // 已完成后的重复调用不需要再次清理，也不应终止进程。
        system.shutdown().await;

        assert!(
            system
                .persistence()
                .transaction(async |_| Ok::<(), sea_orm::DbErr>(()))
                .await
                .is_err()
        );
        assert!(system.agent_event_hub().subscribe("offline").await.is_err());
        assert!(matches!(agent_events.try_recv(), Err(TryRecvError::Closed)));
        assert!(system.list_agents().await.is_err());

        // 重新打开数据库，确认关闭前提交的数据仍然可读。
        let reopened = System::new(&url).await.unwrap();
        let agents = reopened.list_agents().await.unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].id, "offline");
    }

    #[tokio::test]
    async fn immediate_shutdown_signal_notifies_waiters_without_cleaning_up_system() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let waiter = tokio::spawn({
            let system = system.clone();
            async move { system.wait_for_immediate_shutdown_signal().await }
        });
        tokio::task::yield_now().await;

        system.request_immediate_shutdown();
        tokio::time::timeout(std::time::Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
        // 请求状态会保留，晚开始等待的入口协调者也不会错过。
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            system.wait_for_immediate_shutdown_signal(),
        )
        .await
        .unwrap();
        assert!(!system.list_available_providers().is_empty());

        system.shutdown().await;
    }

    #[tokio::test]
    async fn safe_shutdown_polling_waits_for_all_active_actor_states() {
        let system = System::new("sqlite::memory:").await.unwrap();
        for (id, running, state) in [
            ("running-exit", true, AgentActorState::Running),
            ("running-pause", true, AgentActorState::Running),
            ("pausing", true, AgentActorState::Pausing),
            ("stopping", true, AgentActorState::Stopping),
            ("paused", true, AgentActorState::Paused),
            ("stopped", true, AgentActorState::Stopped),
        ] {
            insert_agent(&system, id, running, state, false).await;
        }
        let polling_task = tokio::spawn({
            let system = system.clone();
            async move { system.run_safe_shutdown_polling().await }
        });

        // Paused 和 Stopped 不会阻止关闭，但其余活动状态必须继续等待。
        tokio::time::sleep(SAFE_SHUTDOWN_POLL_INTERVAL * 2).await;
        assert!(!system.safe_shutdown_signal.is_cancelled());

        system
            .persistence()
            .transaction(async |transaction| {
                for (id, running, state) in [
                    ("running-exit", false, AgentActorState::NoActor),
                    ("running-pause", true, AgentActorState::Paused),
                    ("pausing", true, AgentActorState::Paused),
                    ("stopping", true, AgentActorState::Stopped),
                ] {
                    entity::agent::ActiveModel {
                        id: Set(id.to_owned()),
                        actor_running: Set(running),
                        actor_state: Set(state.to_string()),
                        ..Default::default()
                    }
                    .update(transaction)
                    .await?;
                }
                Ok::<(), sea_orm::DbErr>(())
            })
            .await
            .unwrap();

        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            system.wait_for_safe_shutdown_signal(),
        )
        .await
        .unwrap();
        polling_task.await.unwrap();
        system.shutdown().await;
    }

    #[tokio::test]
    async fn safe_shutdown_polling_failure_requests_immediate_shutdown() {
        let system = System::new("sqlite::memory:").await.unwrap();
        system.shutdown().await;

        let polling_task = tokio::spawn({
            let system = system.clone();
            async move { system.run_safe_shutdown_polling().await }
        });
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            system.wait_for_immediate_shutdown_signal(),
        )
        .await
        .unwrap();
        assert!(!system.safe_shutdown_signal.is_cancelled());
        polling_task.await.unwrap();
    }

    #[tokio::test]
    async fn new_restores_facilities_and_recovers_online_agents() {
        let directory = tempfile::tempdir().unwrap();
        let url = database_url(&directory);
        let system = System::new(&url).await.unwrap();
        insert_agent(&system, "running", true, AgentActorState::Running, false).await;
        insert_agent(&system, "paused", true, AgentActorState::Paused, false).await;
        insert_agent(&system, "offline", false, AgentActorState::NoActor, false).await;
        insert_agent(&system, "archived", false, AgentActorState::NoActor, true).await;
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("paused".to_owned()),
                    error: Set(Some("stale error".to_owned())),
                    ..Default::default()
                }
                .update(transaction)
                .await
            })
            .await
            .unwrap();
        drop(system);

        let system = System::new(&url).await.unwrap();
        for id in ["running", "paused", "offline", "archived"] {
            assert!(system.agent_event_hub().subscribe(id).await.is_ok());
            assert!(system.agent_command_hub().queue(id).await.is_some());
        }
        wait_for_no_actor(&system, "running").await;
        let paused = stored_agent(&system, "paused").await;
        assert!(paused.actor_running);
        assert_eq!(paused.error, None);
        assert!(!stored_agent(&system, "offline").await.actor_running);
        assert!(!stored_agent(&system, "archived").await.actor_running);

        system
            .agent_command_hub()
            .push("paused", AgentCommand::Resume)
            .await
            .unwrap();
        wait_for_no_actor(&system, "paused").await;
    }

    #[tokio::test]
    async fn new_rejects_inconsistent_state_before_spawning_any_actor() {
        let directory = tempfile::tempdir().unwrap();
        let url = database_url(&directory);
        let system = System::new(&url).await.unwrap();
        insert_agent(&system, "valid", true, AgentActorState::Running, false).await;
        insert_agent(&system, "invalid", true, AgentActorState::NoActor, false).await;

        let result = AssertUnwindSafe(System::new(&url)).catch_unwind().await;
        assert!(result.is_err());
        let valid = stored_agent(&system, "valid").await;
        assert!(valid.actor_running);
        assert_eq!(valid.actor_state, AgentActorState::Running.to_string());
    }

    #[tokio::test]
    async fn new_rejects_offline_non_no_actor_and_online_archived_agents() {
        for (actor_running, actor_state, archived) in [
            (false, AgentActorState::Paused, false),
            (true, AgentActorState::Running, true),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let url = database_url(&directory);
            let system = System::new(&url).await.unwrap();
            insert_agent(&system, "invalid", actor_running, actor_state, archived).await;

            let result = AssertUnwindSafe(System::new(&url)).catch_unwind().await;
            assert!(result.is_err());
        }
    }
}
