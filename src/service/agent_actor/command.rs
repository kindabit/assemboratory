use crate::{
    service::agent_command_hub::{AgentCommand, AgentCommandQueue},
    system::System,
};

use super::{
    error::ActorFatalError,
    state::{AgentActorState, set_actor_state},
};

pub(super) async fn actor_command_queue(
    system: &System,
    agent_id: &str,
) -> Result<std::sync::Arc<AgentCommandQueue>, ActorFatalError> {
    system
        .agent_command_hub()
        .queue(agent_id)
        .await
        .ok_or_else(|| ActorFatalError::AgentCommandQueueNotFound(agent_id.to_owned()))
}

pub(super) async fn take_latest_command(queue: &AgentCommandQueue) -> Option<AgentCommand> {
    queue.try_recv().await.pop_back()
}

pub(super) async fn receive_latest_command(queue: &AgentCommandQueue) -> AgentCommand {
    queue
        .recv()
        .await
        .pop_back()
        .expect("a received command batch cannot be empty")
}

pub(super) async fn apply_running_command(
    system: &System,
    agent_id: &str,
    queue: &AgentCommandQueue,
) -> Result<AgentActorState, ActorFatalError> {
    match take_latest_command(queue).await {
        Some(AgentCommand::Stop) => {
            set_actor_state(system, agent_id, AgentActorState::Stopped).await?;
            Ok(AgentActorState::Stopped)
        }
        Some(AgentCommand::Pause) => {
            set_actor_state(system, agent_id, AgentActorState::Paused).await?;
            Ok(AgentActorState::Paused)
        }
        Some(AgentCommand::Resume) | None => Ok(AgentActorState::Running),
    }
}

/// 返回 true 表示已原子地确认没有待处理 User，并释放 Actor。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OperationCommandAction {
    Continue(AgentActorState),
    Stop,
}

pub(super) fn reduce_operation_command(
    state: AgentActorState,
    command: AgentCommand,
) -> OperationCommandAction {
    debug_assert!(matches!(
        state,
        AgentActorState::Running | AgentActorState::Pausing
    ));
    match command {
        AgentCommand::Stop => OperationCommandAction::Stop,
        AgentCommand::Pause if state == AgentActorState::Running => {
            OperationCommandAction::Continue(AgentActorState::Pausing)
        }
        AgentCommand::Resume if state == AgentActorState::Pausing => {
            OperationCommandAction::Continue(AgentActorState::Running)
        }
        AgentCommand::Pause | AgentCommand::Resume => OperationCommandAction::Continue(state),
    }
}

pub(super) async fn apply_operation_command(
    system: &System,
    agent_id: &str,
    state: AgentActorState,
    command: AgentCommand,
) -> Result<OperationCommandAction, ActorFatalError> {
    match reduce_operation_command(state, command) {
        OperationCommandAction::Continue(next_state) => {
            if next_state != state {
                set_actor_state(system, agent_id, next_state).await?;
            }
            Ok(OperationCommandAction::Continue(next_state))
        }
        OperationCommandAction::Stop => Ok(OperationCommandAction::Stop),
    }
}
