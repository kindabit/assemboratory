use serde::Serialize;
use tokio::sync::broadcast;

use crate::service::persistence::derived::AgentSanitized;

#[derive(Clone, Serialize)]
pub enum ServerEvent {
    Shutdown,
    AgentList { agents: Vec<AgentSanitized> },
    AgentCreate { agent: AgentSanitized },
    AgentUpdate { agent: AgentSanitized },
    AgentDelete { agent_id: String },
}

const TOPIC_CAPACITY: usize = 1024;

pub struct ServerEventHub {
    topic: broadcast::Sender<ServerEvent>,
}

impl ServerEventHub {
    pub fn new() -> Self {
        Self {
            topic: broadcast::Sender::new(TOPIC_CAPACITY),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerEvent> {
        self.topic.subscribe()
    }

    pub fn publish(&self, server_event: ServerEvent) {
        // 我们不关心是否有人收到服务器事件
        let _ = self.topic.send(server_event);
    }
}
