use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, TransactionError,
};
use sha2::Digest;
use thiserror::Error;

use crate::{service::persistence::derived::AgentPresetSanitized, types::NetworkParameter};
use crate::{
    service::{
        persistence::entity,
        provider_store::{
            ValidateQuadError,
            types::{Format, Preset},
        },
        secret_store,
    },
    system::{System, SystemLockRequest, SystemShuttingDown},
};

pub struct UpsertAgentPresetParameter {
    pub name: String,
    pub description: String,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    /// 创建时必须是 Some；更新时 None 表示保留现有 Key。
    pub key: Option<String>,
    pub network_parameter: NetworkParameter,
}

impl System {
    /// 新建或更新 Agent Preset
    ///
    /// 首先校验 provider_id 、 model_id 、 format 和 preset 四元组。
    /// 然后根据 name 是否存在判断是新建还是更新，如果 name 存在则更新，否则新建。
    /// 如果新建，则 key 不能为空；如果更新，则 key 为空表示不更新 key ，key 不为空表示将 key 更新为新的值。
    /// 如果更新了 key ，则检查旧 key 是否还被使用，如果旧 key 已经不被使用了，则从操作系统 keyring 中将其删除。
    /// 最后返回移除了 key 字段的 [`AgentPresetSanitized`] 对象。
    pub async fn upsert_agent_preset(
        &self,
        parameter: UpsertAgentPresetParameter,
    ) -> Result<AgentPresetSanitized, UpsertAgentPresetError> {
        self.shutdown_guard()?;
        self.provider_store.validate_quad(
            &parameter.provider_id,
            &parameter.model_id,
            parameter.format,
            parameter.preset,
        )?;
        let _locks = self
            .locks
            .acquire_locks([SystemLockRequest::SecretStoreTransaction])
            .await;
        let UpsertAgentPresetParameter {
            name,
            description,
            provider_id,
            model_id,
            format,
            preset,
            key,
            network_parameter,
        } = parameter;
        let name_for_query = name.clone();
        let key_ref = key.as_ref().map(|key| {
            sha2::Sha256::digest(key.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        });
        let active_model = entity::agent_preset::ActiveModel {
            name: Set(name),
            description: Set(description),
            provider_id: Set(provider_id),
            model_id: Set(model_id),
            format: Set(format.to_string()),
            preset: Set(preset.to_string()),
            network_parameter: Set(serde_json::to_value(network_parameter)
                .map_err(UpsertAgentPresetError::InvalidNetworkParameter)?),
            key_ref: match &key_ref {
                Some(key_ref) => Set(key_ref.clone()),
                None => NotSet,
            },
        };
        let (model, obsolete_key_ref) = self
            .persistence
            .transaction(async |transaction| {
                let existing_model = entity::agent_preset::Entity::find_by_id(name_for_query)
                    .one(transaction)
                    .await?;
                if existing_model.is_none() && key.is_none() {
                    return Err(UpsertAgentPresetError::MissingKey);
                }

                let previous_key_ref = existing_model.as_ref().map(|model| model.key_ref.clone());
                if let (Some(key_ref), Some(key)) = (&key_ref, &key) {
                    secret_store::set(key_ref, key).await?;
                }

                let model = if existing_model.is_some() {
                    active_model.update(transaction).await?
                } else {
                    active_model.insert(transaction).await?
                };

                let obsolete_key_ref = match (previous_key_ref, key_ref.as_deref()) {
                    (Some(previous_key_ref), Some(key_ref))
                        if previous_key_ref.as_str() != key_ref =>
                    {
                        let used_by_agent = entity::agent::Entity::find()
                            .filter(entity::agent::Column::KeyRef.eq(&previous_key_ref))
                            .one(transaction)
                            .await?
                            .is_some();
                        let used_by_preset = if used_by_agent {
                            true
                        } else {
                            entity::agent_preset::Entity::find()
                                .filter(entity::agent_preset::Column::KeyRef.eq(&previous_key_ref))
                                .one(transaction)
                                .await?
                                .is_some()
                        };
                        if used_by_preset {
                            None
                        } else {
                            Some(previous_key_ref)
                        }
                    }
                    _ => None,
                };
                Ok((model, obsolete_key_ref))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    UpsertAgentPresetError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        if let Some(key_ref) = obsolete_key_ref {
            secret_store::delete(&key_ref).await?;
        }
        Ok(model.into())
    }

    /// 获取所有 Agent Preset
    pub async fn list_agent_presets(
        &self,
    ) -> Result<Vec<AgentPresetSanitized>, ListAgentPresetsError> {
        self.shutdown_guard()?;
        let models = self
            .persistence
            .transaction(async |transaction| {
                entity::agent_preset::Entity::find().all(transaction).await
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    ListAgentPresetsError::FailToAccessDatabase(error)
                }
            })?;
        Ok(models.into_iter().map(AgentPresetSanitized::from).collect())
    }

    /// 删除 Agent Preset
    ///
    /// 首先检查该 Agent Preset 是否存在，如果存在则删除。
    /// 然后检查被删除的 key 是否还有其它 Agent 或 Agent Preset 在使用，如果没有则从操作系统 keyring 中删除该 key 。
    /// 最后返回被删除的 Agent Preset 。
    pub async fn delete_agent_preset(
        &self,
        name: &str,
    ) -> Result<AgentPresetSanitized, DeleteAgentPresetError> {
        self.shutdown_guard()?;
        let _locks = self
            .locks
            .acquire_locks([SystemLockRequest::SecretStoreTransaction])
            .await;
        let name = name.to_owned();
        let (model, obsolete_key_ref) = self
            .persistence
            .transaction(async |transaction| {
                let model = entity::agent_preset::Entity::find_by_id(name.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| DeleteAgentPresetError::NotFound { name: name.clone() })?;
                let key_ref = model.key_ref.clone();
                entity::agent_preset::Entity::delete_by_id(name.as_str())
                    .exec(transaction)
                    .await?;

                let used_by_agent = entity::agent::Entity::find()
                    .filter(entity::agent::Column::KeyRef.eq(&key_ref))
                    .one(transaction)
                    .await?
                    .is_some();
                let used_by_preset = if used_by_agent {
                    true
                } else {
                    entity::agent_preset::Entity::find()
                        .filter(entity::agent_preset::Column::KeyRef.eq(&key_ref))
                        .one(transaction)
                        .await?
                        .is_some()
                };
                let obsolete_key_ref = if used_by_preset { None } else { Some(key_ref) };
                Ok((model, obsolete_key_ref))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    DeleteAgentPresetError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        if let Some(key_ref) = obsolete_key_ref {
            secret_store::delete(&key_ref).await?;
        }
        Ok(model.into())
    }
}

#[derive(Error, Debug)]
pub enum UpsertAgentPresetError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error(transparent)]
    InvalidProviderQuad(#[from] ValidateQuadError),
    #[error("key is required when creating an agent preset")]
    MissingKey,
    #[error("invalid network parameter")]
    InvalidNetworkParameter(#[source] serde_json::Error),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToSetKey(#[from] secret_store::SetError),
    #[error(transparent)]
    FailToDeleteKey(#[from] secret_store::DeleteError),
}

#[derive(Error, Debug)]
pub enum ListAgentPresetsError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum DeleteAgentPresetError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error("agent preset {name} does not exist")]
    NotFound { name: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToDeleteKey(#[from] secret_store::DeleteError),
}
