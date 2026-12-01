//! 关于 System 的备忘
//!
//! 公开接口都需要调用 [`System::shutdown_guard`]

pub mod accepted_request;
pub mod agent;
pub mod agent_preset;
pub mod blob;
pub mod command_agent;
pub mod listen_agent_event;
pub mod listen_server_event;
pub mod message_agent;
pub mod provider;

use std::sync::Arc;

use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, TransactionError};
use thiserror::Error;
use tokio::sync::{Mutex, OwnedMutexGuard, RwLock};

use crate::{
    service::{
        agent_actor::{AgentActorState, SpawnAgentActorError, spawn_agent_actor},
        agent_command_hub::{AgentCommandHub, CreateQueueError},
        agent_event_hub::{AgentEventHub, CreateTopicError},
        persistence::{self, Persistence, entity},
        provider_store::{self, ProviderStore},
        server_event_hub::{ServerEvent, ServerEventHub},
        tool_store::{self, ToolStore},
    },
    types::LockRegistry,
};

#[derive(Clone)]
pub struct System {
    locks: SystemLocks,

    persistence: Persistence,

    tool_store: Arc<ToolStore>,

    provider_store: Arc<ProviderStore>,

    agent_command_hub: Arc<AgentCommandHub>,

    agent_event_hub: Arc<AgentEventHub>,

    server_event_hub: Arc<ServerEventHub>,

    /// 写锁覆盖整个清理过程，内部状态记录清理是否已经完成。
    shutdown_state: Arc<RwLock<ShutdownState>>,
}

enum ShutdownState {
    Running,
    ShuttingDown,
    Complete,
}

impl System {
    pub async fn new(database_url: &str) -> Result<Self, NewError> {
        let system = Self {
            locks: SystemLocks::new(),
            persistence: persistence::create_persistence(database_url)
                .await
                .map_err(NewError::FailToCreatePersistenceHandle)?,
            tool_store: Arc::new(tool_store::create_tool_store()),
            provider_store: Arc::new(provider_store::create_provider_store()),
            agent_command_hub: Arc::new(AgentCommandHub::new()),
            agent_event_hub: Arc::new(AgentEventHub::new()),
            server_event_hub: Arc::new(ServerEventHub::new()),
            shutdown_state: Arc::new(RwLock::new(ShutdownState::Running)),
        };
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

        for agent in agents_to_recover {
            spawn_agent_actor(system.clone(), agent.id).map_err(NewError::FailToSpawnAgentActor)?;
        }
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

    fn shutdown_guard(&self) -> Result<(), SystemShuttingDown> {
        let Ok(state) = self.shutdown_state.try_read() else {
            return Err(SystemShuttingDown);
        };
        if matches!(*state, ShutdownState::Running) {
            Ok(())
        } else {
            Err(SystemShuttingDown)
        }
    }

    /// 清理系统资源、广播关机事件，然后不依赖入口直接终止进程。
    ///
    /// 并发调用会等待同一次清理完成。
    pub(crate) async fn shutdown(&self) -> ! {
        let mut state = self.shutdown_state.write().await;
        if !matches!(*state, ShutdownState::Complete) {
            *state = ShutdownState::ShuttingDown;

            self.agent_command_hub.clear_all().await;
            self.agent_event_hub.close_all().await;
            if let Err(error) = self.persistence.close().await {
                tracing::error!(error = %error, "failed to close database during shutdown");
            }

            // 外部监听者收到 Shutdown 后可能立即停止运行时，因此先完成资源清理。
            let _locks = self
                .locks
                .acquire_locks([SystemLockRequest::ServerEventHub])
                .await;
            self.server_event_hub.publish(ServerEvent::Shutdown);
            *state = ShutdownState::Complete;
        }
        std::process::exit(1);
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

#[derive(Clone, Copy, Error, Debug)]
#[error("system is shutting down")]
pub struct SystemShuttingDown;

#[derive(Error, Debug)]
pub enum NewError {
    #[error(transparent)]
    FailToCreatePersistenceHandle(persistence::CreateHandleError),
    #[error(transparent)]
    FailToLoadAgents(sea_orm::DbErr),
    #[error(transparent)]
    FailToClearAgentError(sea_orm::DbErr),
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

    use super::{
        ShutdownState, System, SystemLockRequest, SystemLocks, agent::ConfigAgentParameter,
        agent_preset::UpsertAgentPresetParameter,
    };
    use crate::{
        service::{
            agent_actor::AgentActorState,
            agent_command_hub::AgentCommand,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        types::{AbstractUserMessage, NetworkParameter},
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
                    name: Set("test agent".to_owned()),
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
        let shutdown_lock = system
            .locks()
            .acquire_locks([SystemLockRequest::ServerEventHub])
            .await;
        let shutdown_task = tokio::spawn({
            let system = system.clone();
            async move { system.shutdown().await }
        });

        // 等数据库关闭；测试持有的服务器事件锁会阻止 shutdown 广播并退出进程。
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let result = system
                    .persistence()
                    .transaction(async |_| Ok::<(), sea_orm::DbErr>(()))
                    .await;
                if result.is_err() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        assert!(system.agent_event_hub().subscribe("offline").await.is_err());
        assert!(matches!(agent_events.try_recv(), Err(TryRecvError::Closed)));
        assert!(system.list_agents().await.is_err());
        assert!(!shutdown_task.is_finished());
        shutdown_task.abort();
        assert!(shutdown_task.await.unwrap_err().is_cancelled());
        drop(shutdown_lock);

        // 重新打开数据库，确认关闭前提交的数据仍然可读。
        let reopened = System::new(&url).await.unwrap();
        let agents = reopened.list_agents().await.unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].id, "offline");
    }

    #[tokio::test]
    async fn all_public_interfaces_reject_calls_after_shutdown_starts() {
        fn assert_shutting_down<T, E: std::fmt::Display>(result: Result<T, E>) {
            let Err(error) = result else {
                panic!("public interface unexpectedly succeeded during shutdown");
            };
            assert_eq!(error.to_string(), "system is shutting down");
        }

        let system = System::new("sqlite::memory:").await.unwrap();
        let read_guard = system.shutdown_state.read().await;
        assert!(system.list_available_providers().is_ok());
        drop(read_guard);

        let shutdown_lock = system
            .locks()
            .acquire_locks([SystemLockRequest::ServerEventHub])
            .await;
        let shutdown_task = tokio::spawn({
            let system = system.clone();
            async move { system.shutdown().await }
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while system
                .shutdown_state
                .try_read()
                .is_ok_and(|state| matches!(*state, ShutdownState::Running))
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let network_parameter = || NetworkParameter {
            connection_timeout: 1000,
            streaming_first_token_timeout: 1000,
            streaming_sse_timeout: 1000,
            non_streaming_response_timeout: 1000,
        };

        assert_shutting_down(system.list_available_providers());
        assert_shutting_down(
            system
                .upsert_agent_preset(UpsertAgentPresetParameter {
                    name: "preset".to_owned(),
                    description: String::new(),
                    provider_id: "provider".to_owned(),
                    model_id: "model".to_owned(),
                    format: Format::OpenAIChatCompletions,
                    preset: Preset::Off,
                    key: None,
                    network_parameter: network_parameter(),
                })
                .await,
        );
        assert_shutting_down(system.list_agent_presets().await);
        assert_shutting_down(system.delete_agent_preset("preset").await);
        assert_shutting_down(system.create_agent("agent", "preset").await);
        assert_shutting_down(system.archive_agent("agent").await);
        assert_shutting_down(system.unarchive_agent("agent").await);
        assert_shutting_down(system.delete_agent("agent").await);
        assert_shutting_down(
            system
                .config_agent(
                    "agent",
                    ConfigAgentParameter {
                        provider_id: "provider".to_owned(),
                        model_id: "model".to_owned(),
                        format: Format::OpenAIChatCompletions,
                        preset: Preset::Off,
                        key: None,
                        network_parameter: network_parameter(),
                    },
                )
                .await,
        );
        assert_shutting_down(
            system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: "message".to_owned(),
                        media_list: Vec::new(),
                    },
                    Vec::new(),
                )
                .await,
        );
        assert_shutting_down(system.command_agent("agent", AgentCommand::Stop).await);
        assert_shutting_down(system.listen_agent_event("agent").await);
        assert_shutting_down(system.get_agent_snapshot("agent").await);
        assert_shutting_down(system.get_agent_history("agent", 0).await);
        assert_shutting_down(system.listen_server_event().await);
        assert_shutting_down(system.list_agents().await);
        assert_shutting_down(
            system
                .get_media("media", crate::system::blob::RequestedMediaRange::Full)
                .await,
        );
        assert_shutting_down(system.get_preview("media").await);

        assert!(!shutdown_task.is_finished());
        shutdown_task.abort();
        assert!(shutdown_task.await.unwrap_err().is_cancelled());
        drop(shutdown_lock);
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
