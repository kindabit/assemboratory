pub mod agent;
pub mod agent_preset;
pub mod message_agent;

use std::sync::Arc;

use thiserror::Error;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::{
    service::{
        agent_command_hub::AgentCommandHub,
        agent_event_hub::AgentEventHub,
        persistence::{self, Persistence},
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

    provider_store: Arc<ProviderStore>,

    agent_command_hub: Arc<AgentCommandHub>,

    agent_event_hub: Arc<AgentEventHub>,

    server_event_hub: Arc<ServerEventHub>,
}

impl System {
    pub async fn new(database_url: &str) -> Result<Self, NewError> {
        Ok(Self {
            locks: SystemLocks::new(),
            persistence: persistence::create_persistence(database_url)
                .await
                .map_err(NewError::FailToCreatePersistenceHandle)?,
            tool_store: Arc::new(tool_store::create_tool_store()),
            provider_store: Arc::new(provider_store::create_provider_store()),
            agent_command_hub: Arc::new(AgentCommandHub::new()),
            agent_event_hub: Arc::new(AgentEventHub::new()),
            server_event_hub: Arc::new(ServerEventHub::new()),
        })
    }
}

/// 系统中的锁集合。
///
/// 克隆后仍引用同一组锁，可以移动进 `tokio::spawn` 创建的任务。
#[derive(Clone)]
pub struct SystemLocks {
    /// 确保 secret_store 模块内的函数调用与相关的数据库事务按正确顺序发生
    secret_store_transaction_lock: Arc<Mutex<()>>,

    /// per-agent 锁
    agent_transaction_locks: Arc<LockRegistry>,

    /// per-agent 锁
    agent_command_hub_locks: Arc<LockRegistry>,

    /// per-agent 锁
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
}

#[cfg(test)]
mod tests {
    use super::{SystemLockRequest, SystemLocks};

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
}
