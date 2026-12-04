use std::{collections::HashMap, sync::Arc};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::service::persistence::{derived::AgentSanitized, entity};

/// 时间单位：毫秒
#[derive(Clone, Serialize, Deserialize)]
pub struct NetworkParameter {
    /// 建立 TCP/TLS 连接的最长等待时间
    pub connection_timeout: u64,
    /// 流式请求收到首个响应体字节前允许的最长等待时间
    pub streaming_first_token_timeout: u64,
    /// 流式请求收到首个字节后，相邻响应体分块之间允许的最长间隔
    pub streaming_sse_timeout: u64,
    /// 非流式请求从发起到响应体读取完成的总时限
    pub non_streaming_response_timeout: u64,
}

impl NetworkParameter {
    pub fn validate(&self) -> bool {
        self.connection_timeout > 0
            && self.streaming_first_token_timeout > 0
            && self.streaming_sse_timeout > 0
            && self.non_streaming_response_timeout > 0
    }
}

#[derive(Clone)]
pub struct ClosedNeighbourhood {
    pub parent: Option<AgentSanitized>,
    pub agent: AgentSanitized,
    pub siblings: Vec<AgentSanitized>,
    pub children: Vec<AgentSanitized>,
}

pub(crate) struct NeighbourhoodModels {
    parent: Option<entity::agent::Model>,
    agent: entity::agent::Model,
    siblings: Vec<entity::agent::Model>,
    children: Vec<entity::agent::Model>,
}

impl NeighbourhoodModels {
    pub(crate) fn contains_name(&self, name: &str) -> bool {
        self.parent
            .iter()
            .chain(std::iter::once(&self.agent))
            .chain(self.siblings.iter())
            .chain(self.children.iter())
            .any(|agent| agent.name == name)
    }
}

impl From<NeighbourhoodModels> for ClosedNeighbourhood {
    fn from(neighbourhood: NeighbourhoodModels) -> Self {
        Self {
            parent: neighbourhood.parent.map(AgentSanitized::from),
            agent: neighbourhood.agent.into(),
            siblings: neighbourhood
                .siblings
                .into_iter()
                .map(AgentSanitized::from)
                .collect(),
            children: neighbourhood
                .children
                .into_iter()
                .map(AgentSanitized::from)
                .collect(),
        }
    }
}

pub(crate) fn neighbourhood_models(
    agents: &[entity::agent::Model],
    agent_id: &str,
) -> Option<NeighbourhoodModels> {
    let agent = agents.iter().find(|agent| agent.id == agent_id)?.clone();
    let parent = agent
        .parent_id
        .as_ref()
        .and_then(|parent_id| agents.iter().find(|agent| &agent.id == parent_id))
        .cloned();
    let mut siblings: Vec<_> = agents
        .iter()
        .filter(|candidate| candidate.id != agent.id && candidate.parent_id == agent.parent_id)
        .cloned()
        .collect();
    let mut children: Vec<_> = agents
        .iter()
        .filter(|candidate| candidate.parent_id.as_deref() == Some(agent.id.as_str()))
        .cloned()
        .collect();
    let sort = |agents: &mut Vec<entity::agent::Model>| {
        agents.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
    };
    sort(&mut siblings);
    sort(&mut children);
    Some(NeighbourhoodModels {
        parent,
        agent,
        siblings,
        children,
    })
}

#[derive(Clone)]
pub struct AbstractMedia {
    pub mime: String,
    pub blob: Vec<u8>,
}

impl Serialize for AbstractMedia {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.mime.is_empty() {
            return Err(serde::ser::Error::custom(
                "media MIME type must not be empty",
            ));
        }

        let data_url = format!("data:{};base64,{}", self.mime, STANDARD.encode(&self.blob),);
        serializer.serialize_str(&data_url)
    }
}

impl<'de> Deserialize<'de> for AbstractMedia {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let data_url = String::deserialize(deserializer)?;
        let data_url_without_prefix = data_url
            .strip_prefix("data:")
            .ok_or_else(|| serde::de::Error::custom("media data URL must start with `data:`"))?;
        let (mime, encoded_blob) = data_url_without_prefix
            .split_once(";base64,")
            .ok_or_else(|| serde::de::Error::custom("media data URL must contain `;base64,`"))?;

        if mime.is_empty() {
            return Err(serde::de::Error::custom(
                "media data URL MIME type must not be empty",
            ));
        }

        let blob = STANDARD.decode(encoded_blob).map_err(|error| {
            serde::de::Error::custom(format_args!(
                "media data URL contains invalid Base64 data: {error}"
            ))
        })?;

        Ok(Self {
            mime: mime.to_string(),
            blob,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AbstractSystemMessage {
    pub text: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AbstractUserMessage {
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AbstractCotMessage {
    pub text: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AbstractOutputMessage {
    pub text: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AbstractToolCallMessage {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AbstractToolResultMessage {
    pub id: String,
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum AbstractMessage {
    System(AbstractSystemMessage),
    User(AbstractUserMessage),
    Cot(AbstractCotMessage),
    Output(AbstractOutputMessage),
    ToolCall(AbstractToolCallMessage),
    ToolResult(AbstractToolResultMessage),
}

impl AbstractMessage {
    pub fn message_type(&self) -> AbstractMessageType {
        match self {
            AbstractMessage::System(_) => AbstractMessageType::System,
            AbstractMessage::User(_) => AbstractMessageType::User,
            AbstractMessage::Cot(_) => AbstractMessageType::Cot,
            AbstractMessage::Output(_) => AbstractMessageType::Output,
            AbstractMessage::ToolCall(_) => AbstractMessageType::ToolCall,
            AbstractMessage::ToolResult(_) => AbstractMessageType::ToolResult,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AbstractMessageType {
    System,
    User,
    Cot,
    Output,
    ToolCall,
    ToolResult,
}

impl AbstractMessageType {
    pub fn to_string(&self) -> String {
        match self {
            AbstractMessageType::System => "System".to_string(),
            AbstractMessageType::User => "User".to_string(),
            AbstractMessageType::Cot => "Cot".to_string(),
            AbstractMessageType::Output => "Output".to_string(),
            AbstractMessageType::ToolCall => "ToolCall".to_string(),
            AbstractMessageType::ToolResult => "ToolResult".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "System" => Some(Self::System),
            "User" => Some(Self::User),
            "Cot" => Some(Self::Cot),
            "Output" => Some(Self::Output),
            "ToolCall" => Some(Self::ToolCall),
            "ToolResult" => Some(Self::ToolResult),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelResponseFinishReason {
    Stop,
    Length,
    ContentFilter,
    ToolCalls,
    InsufficientSystemResource,
    Aborted,
    Sensitive,
    ModelContextWindowExceeded,
    NetworkError,
}

impl ModelResponseFinishReason {
    pub fn to_string(&self) -> String {
        match self {
            Self::Stop => "Stop".to_string(),
            Self::Length => "Length".to_string(),
            Self::ContentFilter => "ContentFilter".to_string(),
            Self::ToolCalls => "ToolCalls".to_string(),
            Self::InsufficientSystemResource => "InsufficientSystemResource".to_string(),
            Self::Aborted => "Aborted".to_string(),
            Self::Sensitive => "Sensitive".to_string(),
            Self::ModelContextWindowExceeded => "ModelContextWindowExceeded".to_string(),
            Self::NetworkError => "NetworkError".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "Stop" => Some(Self::Stop),
            "Length" => Some(Self::Length),
            "ContentFilter" => Some(Self::ContentFilter),
            "ToolCalls" => Some(Self::ToolCalls),
            "InsufficientSystemResource" => Some(Self::InsufficientSystemResource),
            "Aborted" => Some(Self::Aborted),
            "Sensitive" => Some(Self::Sensitive),
            "ModelContextWindowExceeded" => Some(Self::ModelContextWindowExceeded),
            "NetworkError" => Some(Self::NetworkError),
            _ => None,
        }
    }
}

/// 不变量：cache_hit_tokens + cache_miss_tokens = prompt_tokens
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelResponseUsage {
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub cache_hit_tokens: Option<i32>,
    pub cache_miss_tokens: Option<i32>,
}

#[derive(Clone, Serialize)]
pub enum ModelResponseDelta {
    Cot(AbstractCotMessage),
    Output(AbstractOutputMessage),
    ToolCallId { index: i64, text: String },
    ToolCallName { index: i64, text: String },
    ToolCallArguments { index: i64, text: String },
    Usage(ModelResponseUsage),
    Finish(ModelResponseFinishReason),
}

pub struct ModelResponse {
    pub output: AbstractOutputMessage,
    pub cot: AbstractCotMessage,
    pub tool_calls: Vec<AbstractToolCallMessage>,
    pub finish_reason: ModelResponseFinishReason,
    pub usage: ModelResponseUsage,
}

/// 在流式传输过程中逐步累积的可变响应快照
#[derive(Default, Clone, Serialize)]
pub struct ModelResponseSnapshot {
    pub output: AbstractOutputMessage,
    pub cot: AbstractCotMessage,
    pub tool_calls: Vec<AbstractToolCallMessage>,
    pub finish_reason: Option<ModelResponseFinishReason>,
    pub usage: Option<ModelResponseUsage>,
}

pub struct LockRegistry {
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl LockRegistry {
    pub fn new() -> Self {
        Self {
            locks: Mutex::new(HashMap::new()),
        }
    }

    pub async fn lock(&self, key: &str) -> OwnedMutexGuard<()> {
        let lock = self
            .locks
            .lock()
            .await
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone();
        lock.lock_owned().await
    }

    pub async fn remove(&self, key: &str) {
        self.locks.lock().await.remove(key);
    }

    #[cfg(test)]
    pub async fn contains_key(&self, key: &str) -> bool {
        self.locks.lock().await.contains_key(key)
    }
}
