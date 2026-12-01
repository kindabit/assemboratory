use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use serde::Deserialize;
use thiserror::Error;
use tokio::sync::{Mutex, Notify, RwLock};

const COMMAND_QUEUE_CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum AgentCommand {
    Pause,
    Stop,
    Resume,
}

pub struct AgentCommandHub {
    queues: RwLock<HashMap<String, Arc<AgentCommandQueue>>>,
}

impl AgentCommandHub {
    pub fn new() -> Self {
        Self {
            queues: RwLock::new(HashMap::new()),
        }
    }

    pub async fn create_queue(&self, agent_id: &str) -> Result<(), CreateQueueError> {
        let mut queues = self.queues.write().await;
        if queues.contains_key(agent_id) {
            Err(CreateQueueError::SameAgentCommandQueueExist {
                agent_id: agent_id.to_owned(),
            })
        } else {
            queues.insert(agent_id.to_owned(), Arc::new(AgentCommandQueue::new()));
            Ok(())
        }
    }

    pub async fn remove_queue(&self, agent_id: &str) {
        self.queues.write().await.remove(agent_id);
    }

    pub async fn queue(&self, agent_id: &str) -> Option<Arc<AgentCommandQueue>> {
        self.queues.read().await.get(agent_id).cloned()
    }

    pub async fn clear_queue(&self, agent_id: &str) {
        if let Some(queue) = self.queue(agent_id).await {
            queue.clear().await;
        }
    }

    pub async fn clear_all(&self) {
        let agent_ids: Vec<_> = self.queues.read().await.keys().cloned().collect();
        for agent_id in agent_ids {
            self.clear_queue(&agent_id).await;
        }
    }

    pub async fn push(&self, agent_id: &str, command: AgentCommand) -> Result<(), PushError> {
        let queue =
            self.queue(agent_id)
                .await
                .ok_or_else(|| PushError::AgentCommandQueueNotExist {
                    agent_id: agent_id.to_owned(),
                })?;
        queue.push(agent_id, command).await
    }
}

pub struct AgentCommandQueue {
    commands: Mutex<VecDeque<AgentCommand>>,
    notify: Notify,
}

impl AgentCommandQueue {
    fn new() -> Self {
        Self {
            commands: Mutex::new(VecDeque::with_capacity(COMMAND_QUEUE_CAPACITY)),
            notify: Notify::new(),
        }
    }

    async fn push(&self, agent_id: &str, command: AgentCommand) -> Result<(), PushError> {
        let mut commands = self.commands.lock().await;
        if commands.len() >= COMMAND_QUEUE_CAPACITY {
            return Err(PushError::QueueFull {
                agent_id: agent_id.to_owned(),
                capacity: COMMAND_QUEUE_CAPACITY,
            });
        }
        commands.push_back(command);
        drop(commands);
        // 一个 Agent 至多一个 Actor；notify_one 在没有等待者时也保留一个许可。
        self.notify.notify_one();
        Ok(())
    }

    async fn clear(&self) {
        self.commands.lock().await.clear();
    }

    pub async fn try_recv(&self) -> VecDeque<AgentCommand> {
        let mut commands = self.commands.lock().await;
        if commands.is_empty() {
            VecDeque::new()
        } else {
            std::mem::take(&mut *commands)
        }
    }

    /// 等待命令到达，然后返回当前完整命令队列。
    pub async fn recv(&self) -> VecDeque<AgentCommand> {
        loop {
            let commands = self.try_recv().await;
            if !commands.is_empty() {
                return commands;
            }
            self.notify.notified().await;
        }
    }
}

#[derive(Error, Debug)]
pub enum CreateQueueError {
    #[error("same agent command queue exist, agent_id: {agent_id}")]
    SameAgentCommandQueueExist { agent_id: String },
}

#[derive(Error, Debug)]
pub enum PushError {
    #[error("agent command queue not exist, agent_id: {agent_id}")]
    AgentCommandQueueNotExist { agent_id: String },
    #[error("agent command queue is full, agent_id: {agent_id}, capacity: {capacity}")]
    QueueFull { agent_id: String, capacity: usize },
}
