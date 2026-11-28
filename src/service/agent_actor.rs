use serde::Serialize;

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
