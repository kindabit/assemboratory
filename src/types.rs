use serde::{Deserialize, Serialize};

/// 时间单位：毫秒
#[derive(Serialize, Deserialize)]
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

#[derive(Serialize)]
pub enum AgentActorState {
    NoActor,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
}

impl AgentActorState {
    pub fn to_string(&self) -> String {
        match self {
            AgentActorState::NoActor => "NoActor".to_string(),
            AgentActorState::Running => "Running".to_string(),
            AgentActorState::Pausing => "Pausing".to_string(),
            AgentActorState::Paused => "Paused".to_string(),
            AgentActorState::Stopping => "Stopping".to_string(),
            AgentActorState::Stopped => "Stopped".to_string(),
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        match s {
            "NoActor" => Some(Self::NoActor),
            "Running" => Some(Self::Running),
            "Pausing" => Some(Self::Pausing),
            "Paused" => Some(Self::Paused),
            "Stopping" => Some(Self::Stopping),
            "Stopped" => Some(Self::Stopped),
            _ => None,
        }
    }
}
