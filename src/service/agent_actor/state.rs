use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};
use serde::Serialize;

use crate::{
    service::{persistence::entity, server_event_hub::ServerEvent},
    system::{System, SystemLockRequest},
};

use super::error::{ActorFatalError, flatten_transaction};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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

pub(super) async fn load_actor_state(
    system: &System,
    agent_id: &str,
) -> Result<AgentActorState, ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([SystemLockRequest::AgentTransaction {
            agent_id: agent_id.to_owned(),
        }])
        .await;
    let agent_id = agent_id.to_owned();
    flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let agent = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| ActorFatalError::AgentNotFound(agent_id.clone()))?;
                if agent.archived {
                    return Err(ActorFatalError::AgentArchived(agent_id.clone()));
                }
                if !agent.actor_running {
                    return Err(ActorFatalError::InvariantViolated(
                        "an online Actor must have actor_running=true".to_owned(),
                    ));
                }
                AgentActorState::from_string(&agent.actor_state).ok_or_else(|| {
                    ActorFatalError::InvariantViolated(format!(
                        "unknown actor state: {}",
                        agent.actor_state
                    ))
                })
            })
            .await,
    )
}

pub(super) async fn set_actor_state(
    system: &System,
    agent_id: &str,
    state: AgentActorState,
) -> Result<(), ActorFatalError> {
    assert_ne!(state, AgentActorState::NoActor);
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::AgentCommandHub {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::ServerEventHub,
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let agent = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| {
                        ActorFatalError::AgentNotFound(agent_id_for_transaction.clone())
                    })?;
                let agent = entity::agent::ActiveModel {
                    id: Set(agent.id),
                    actor_running: Set(true),
                    actor_state: Set(state.to_string()),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok(agent)
            })
            .await,
    )?;
    system.server_event_hub().publish(ServerEvent::AgentUpdate {
        agent: agent.into(),
    });
    Ok(())
}
