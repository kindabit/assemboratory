use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait, TransactionError};
use thiserror::Error;

use crate::{
    service::{
        agent_actor::AgentActorState,
        agent_command_hub::CreateQueueError,
        agent_event_hub::CreateTopicError,
        persistence::{derived::AgentSanitized, entity},
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest},
};

impl System {
    /// 使用指定 Agent Preset 创建 Agent
    pub async fn create_agent(
        &self,
        agent_name: &str,
        agent_preset_name: &str,
    ) -> Result<AgentSanitized, CreateAgentError> {
        // 与 Preset 删除互斥，避免预设的 Key 在 Agent 写入前被删除。
        // 同时保证服务器事件的发布顺序与相关数据库事务的提交顺序一致。
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::SecretStoreTransaction,
                SystemLockRequest::ServerEventHub,
            ])
            .await;
        let agent_name = agent_name.to_owned();
        let agent_preset_name = agent_preset_name.to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let created_at = chrono::Utc::now().timestamp_millis();

        let model = self
            .persistence
            .transaction(async |transaction| {
                let preset = entity::agent_preset::Entity::find_by_id(agent_preset_name.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| CreateAgentError::AgentPresetNotFound {
                        name: agent_preset_name.clone(),
                    })?;

                entity::agent::ActiveModel {
                    id: Set(id),
                    name: Set(agent_name),
                    provider_id: Set(preset.provider_id),
                    model_id: Set(preset.model_id),
                    format: Set(preset.format),
                    preset: Set(preset.preset),
                    network_parameter: Set(preset.network_parameter),
                    key_ref: Set(preset.key_ref),
                    actor_running: Set(false),
                    archived: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(None),
                    created_at: Set(created_at),
                }
                .insert(transaction)
                .await
                .map_err(CreateAgentError::FailToAccessDatabase)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    CreateAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.agent_event_hub.create_topic(&model.id).await?;
        self.agent_command_hub.create_queue(&model.id).await?;

        self.server_event_hub.publish(ServerEvent::AgentCreate {
            agent: model.clone().into(),
        });
        Ok(model.into())
    }
}

#[derive(Error, Debug)]
pub enum CreateAgentError {
    #[error("agent preset {name} does not exist")]
    AgentPresetNotFound { name: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToCreateAgentEventTopic(#[from] CreateTopicError),
    #[error(transparent)]
    FailToCreateAgentCommandQueue(#[from] CreateQueueError),
}
