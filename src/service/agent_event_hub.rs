use std::collections::HashMap;

use serde::Serialize;
use thiserror::Error;
use tokio::sync::{RwLock, broadcast};

use crate::{
    service::{persistence::derived::AsyncToolCallInfo, tool_store::PendingInteraction},
    types::{AbstractMessageType, ModelResponseDelta},
};

#[derive(Clone, Serialize)]
pub struct InboxMediaVO {
    pub id: String,
    pub inbox_id: i64,
    pub position: i64,
    pub mime: String,
    pub size: u64,
    pub has_preview: bool,
}

#[derive(Clone, Serialize)]
pub struct InboxVO {
    pub id: i64,
    pub agent_id: String,
    pub cut_in: bool,
    pub message_type: AbstractMessageType,
    pub text: Option<String>,
    pub async_tool_execution_id: Option<String>,
    pub created_at: i64,
    pub medias: Vec<InboxMediaVO>,
}

#[derive(Clone, Serialize)]
pub struct MessageMediaVO {
    pub id: String,
    pub message_id: i64,
    pub position: i64,
    pub mime: String,
    pub size: u64,
    pub has_preview: bool,
}

#[derive(Clone, Serialize)]
pub struct MessageVO {
    pub id: i64,
    pub agent_id: String,
    pub message_type: AbstractMessageType,
    pub text: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_arguments: Option<String>,
    pub async_tool_execution_id: Option<String>,
    pub created_at: i64,
    pub medias: Vec<MessageMediaVO>,
}

#[derive(Clone, Serialize)]
pub enum AgentEvent {
    NewInbox {
        inbox: InboxVO,
    },
    InboxRemoved {
        inbox_id: i64,
    },
    MessageAppended {
        message: MessageVO,
    },
    InferenceStarted,
    ModelDelta {
        delta: ModelResponseDelta,
    },
    /// 推理结束，包含正常结束、异常终止或手动停止等各种情况
    InferenceFinished {
        /// 是否因异常结束；正常结束和手动停止均为 false
        is_error: bool,
    },
    AsyncToolExecStarted {
        async_tool_info: AsyncToolCallInfo,
    },
    AsyncToolExecFinished {
        async_tool_execution_id: String,
    },
    /// Agent 在最终 Output 已落库且没有更多待处理 User 后自然结束本轮工作。
    FinalOutput,
    NewInteraction {
        interaction: PendingInteraction,
    },
    InteractionResolved {
        interaction_id: i64,
    },
}

const TOPIC_CAPACITY: usize = 1024;

pub struct AgentEventHub {
    topics: RwLock<HashMap<String, broadcast::Sender<AgentEvent>>>,
}

impl AgentEventHub {
    pub fn new() -> Self {
        Self {
            topics: RwLock::new(HashMap::new()),
        }
    }

    pub async fn create_topic(&self, agent_id: &str) -> Result<(), CreateTopicError> {
        let mut topics = self.topics.write().await;
        if topics.contains_key(agent_id) {
            Err(CreateTopicError::SameAgentTopicExist {
                agent_id: agent_id.to_string(),
            })
        } else {
            topics.insert(agent_id.to_string(), broadcast::Sender::new(TOPIC_CAPACITY));
            Ok(())
        }
    }

    pub async fn remove_topic(&self, agent_id: &str) {
        self.topics.write().await.remove(agent_id);
    }

    pub async fn subscribe(
        &self,
        agent_id: &str,
    ) -> Result<broadcast::Receiver<AgentEvent>, SubscribeError> {
        if let Some(sender) = self.topics.read().await.get(agent_id) {
            Ok(sender.subscribe())
        } else {
            Err(SubscribeError::AgentTopicNotExist {
                agent_id: agent_id.to_string(),
            })
        }
    }

    pub async fn close_all(&self) {
        self.topics.write().await.clear();
    }

    pub async fn publish(
        &self,
        agent_id: &str,
        agent_event: AgentEvent,
    ) -> Result<(), PublishError> {
        if let Some(sender) = self.topics.read().await.get(agent_id) {
            // 我们不关心消息是否有接收者
            let _ = sender.send(agent_event);
            Ok(())
        } else {
            Err(PublishError::AgentTopicNotExist {
                agent_id: agent_id.to_string(),
            })
        }
    }
}

#[derive(Error, Debug)]
pub enum CreateTopicError {
    #[error("same agent topic exist, agent_id: {agent_id}")]
    SameAgentTopicExist { agent_id: String },
}

#[derive(Error, Debug)]
pub enum SubscribeError {
    #[error("agent topic not exist, agent_id: {agent_id}")]
    AgentTopicNotExist { agent_id: String },
}

#[derive(Error, Debug)]
pub enum PublishError {
    #[error("agent topic not exist, agent_id: {agent_id}")]
    AgentTopicNotExist { agent_id: String },
}
