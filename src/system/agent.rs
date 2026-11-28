use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait, TransactionError};
use serde::Serialize;
use thiserror::Error;

use crate::{
    service::{
        persistence::{entity, transaction},
        provider_store::types::{Format, Preset},
    },
    system::System,
    types::{AgentActorState, NetworkParameter},
};

#[derive(Serialize)]
pub struct AgentSanitized {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub actor_running: bool,
    pub archived: bool,
    pub actor_state: AgentActorState,
    pub error: Option<String>,
    pub created_at: i64,
}

impl From<entity::agent::Model> for AgentSanitized {
    fn from(model: entity::agent::Model) -> Self {
        Self {
            id: model.id,
            name: model.name,
            provider_id: model.provider_id,
            model_id: model.model_id,
            format: Format::from_string(&model.format)
                .expect(&format!("invalid format: {}", model.format)),
            preset: Preset::from_string(&model.preset)
                .expect(&format!("invalid preset: {}", model.preset)),
            network_parameter: serde_json::from_value(model.network_parameter.clone()).expect(
                &format!("invalid network parameter: {}", model.network_parameter),
            ),
            actor_running: model.actor_running,
            archived: model.archived,
            actor_state: AgentActorState::from_string(&model.actor_state)
                .expect(&format!("invalid actor state: {}", model.actor_state)),
            error: model.error,
            created_at: model.created_at,
        }
    }
}

impl System {
    /// 使用指定 Agent Preset 创建 Agent
    pub async fn create_agent(
        &self,
        agent_name: &str,
        agent_preset_name: &str,
    ) -> Result<AgentSanitized, CreateAgentError> {
        // 与 Preset 删除互斥，避免预设的 Key 在 Agent 写入前被删除。
        let _lock = self.secret_store_transaction_lock.lock().await;
        let agent_name = agent_name.to_owned();
        let agent_preset_name = agent_preset_name.to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let created_at = chrono::Utc::now().timestamp_millis();

        let model = transaction(&self.persistence, async |transaction| {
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
            TransactionError::Connection(error) => CreateAgentError::FailToAccessDatabase(error),
            TransactionError::Transaction(error) => error,
        })?;

        Ok(model.into())
    }
}

#[derive(Error, Debug)]
pub enum CreateAgentError {
    #[error("agent preset {name} does not exist")]
    AgentPresetNotFound { name: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}
