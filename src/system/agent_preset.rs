use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder, TransactionError,
};
use serde::Deserialize;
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
    system::{System, SystemLockRequest},
};

#[derive(Deserialize)]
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
    /// 网络异常时的重试次数，0 表示不重试，负数表示无限重试。
    pub network_error_retry: i64,
    /// 服务端错误时的重试次数，0 表示不重试，负数表示无限重试。
    pub server_error_retry: i64,
    /// 模型输出异常时的重试次数，0 表示不重试，负数表示无限重试。
    pub malformed_output_retry: i64,
    /// 缓存保活间隔，单位为分钟；0 表示关闭。
    pub cache_heartbeat_interval: i64,
    /// 触发缓存保活的最小上下文 token 数。
    pub cache_heartbeat_minimal_context: i64,
}

impl System {
    /// 新建或更新 Agent Preset
    ///
    /// 首先 trim name 并校验其不能为空，校验 network_parameter 中的超时值均非零；若 key 为 Some ，则还需校验 key 非空且可作为合法 HTTP Header 值。
    /// 然后校验 provider_id 、 model_id 、 format 和 preset 四元组。
    /// 然后根据 name 是否存在判断是新建还是更新，如果 name 存在则更新，否则新建。
    /// 如果新建，则 key 不能为空；如果更新，则 key 为空表示不更新 key ，key 不为空表示将 key 更新为新的值。
    /// 如果更新了 key ，则检查旧 key 是否还被使用，如果旧 key 已经不被使用了，则从操作系统 keyring 中将其删除。
    /// 最后返回移除了 key 字段的 [`AgentPresetSanitized`] 对象。
    pub async fn upsert_agent_preset(
        &self,
        parameter: UpsertAgentPresetParameter,
    ) -> Result<AgentPresetSanitized, UpsertAgentPresetError> {
        if parameter.name.trim().is_empty() {
            return Err(UpsertAgentPresetError::EmptyName);
        }
        if !parameter.network_parameter.validate() {
            return Err(UpsertAgentPresetError::InvalidNetworkTimeout);
        }
        if parameter.cache_heartbeat_interval < 0 {
            return Err(UpsertAgentPresetError::InvalidCacheHeartbeatInterval);
        }
        if parameter.cache_heartbeat_minimal_context < 0 {
            return Err(UpsertAgentPresetError::InvalidCacheHeartbeatMinimalContext);
        }
        if let Some(key) = parameter.key.as_deref() {
            if key.is_empty() {
                return Err(UpsertAgentPresetError::EmptyKey);
            }
            reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
                .map_err(UpsertAgentPresetError::InvalidKey)?;
        }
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
            network_error_retry,
            server_error_retry,
            malformed_output_retry,
            cache_heartbeat_interval,
            cache_heartbeat_minimal_context,
        } = parameter;
        let name = name.trim().to_owned();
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
            network_error_retry: Set(network_error_retry),
            server_error_retry: Set(server_error_retry),
            malformed_output_retry: Set(malformed_output_retry),
            cache_heartbeat_interval: Set(cache_heartbeat_interval),
            cache_heartbeat_minimal_context: Set(cache_heartbeat_minimal_context),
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
        let models = self
            .persistence
            .transaction(async |transaction| {
                entity::agent_preset::Entity::find()
                    .order_by_asc(entity::agent_preset::Column::Name)
                    .all(transaction)
                    .await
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
    /// 首先 trim name 并校验其不能为空，然后检查该 Agent Preset 是否存在，如果存在则删除。
    /// 然后检查被删除的 key 是否还有其它 Agent 或 Agent Preset 在使用，如果没有则从操作系统 keyring 中删除该 key 。
    /// 最后返回被删除的 Agent Preset 。
    pub async fn delete_agent_preset(
        &self,
        name: &str,
    ) -> Result<AgentPresetSanitized, DeleteAgentPresetError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DeleteAgentPresetError::EmptyName);
        }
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
    #[error("agent preset name must not be empty")]
    EmptyName,
    #[error("network timeouts must not be zero")]
    InvalidNetworkTimeout,
    #[error("cache heartbeat interval must not be negative")]
    InvalidCacheHeartbeatInterval,
    #[error("cache heartbeat minimal context must not be negative")]
    InvalidCacheHeartbeatMinimalContext,
    #[error("key must not be empty")]
    EmptyKey,
    #[error("key must be a valid HTTP header value")]
    InvalidKey(#[source] reqwest::header::InvalidHeaderValue),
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
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum DeleteAgentPresetError {
    #[error("agent preset name must not be empty")]
    EmptyName,
    #[error("agent preset {name} does not exist")]
    NotFound { name: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToDeleteKey(#[from] secret_store::DeleteError),
}

#[cfg(test)]
mod tests {
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};

    use super::{DeleteAgentPresetError, UpsertAgentPresetError, UpsertAgentPresetParameter};
    use crate::{
        service::{
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
        types::NetworkParameter,
    };

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("agent_preset.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    fn parameter(name: &str, key: Option<&str>) -> UpsertAgentPresetParameter {
        UpsertAgentPresetParameter {
            name: name.to_owned(),
            description: "updated".to_owned(),
            provider_id: "commandcode".to_owned(),
            model_id: "deepseek/deepseek-v4.1-flash".to_owned(),
            format: Format::OpenAIChatCompletions,
            preset: Preset::High,
            key: key.map(str::to_owned),
            network_parameter: NetworkParameter {
                connection_timeout: 1000,
                streaming_first_token_timeout: 2000,
                streaming_sse_timeout: 3000,
                non_streaming_response_timeout: 4000,
            },
            network_error_retry: 3,
            server_error_retry: 2,
            malformed_output_retry: 1,
            cache_heartbeat_interval: 10,
            cache_heartbeat_minimal_context: 100,
        }
    }

    async fn insert_preset(system: &System, name: &str, key_ref: &str) {
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_preset::ActiveModel {
                    name: Set(name.to_owned()),
                    description: Set("original".to_owned()),
                    provider_id: Set("unused".to_owned()),
                    model_id: Set("unused".to_owned()),
                    format: Set(Format::OpenAIChatCompletions.to_string()),
                    preset: Set(Preset::Off.to_string()),
                    network_parameter: Set(serde_json::json!({
                        "connection_timeout": 1000,
                        "streaming_first_token_timeout": 1000,
                        "streaming_sse_timeout": 1000,
                        "non_streaming_response_timeout": 1000
                    })),
                    network_error_retry: Set(0),
                    server_error_retry: Set(0),
                    malformed_output_retry: Set(0),
                    cache_heartbeat_interval: Set(0),
                    cache_heartbeat_minimal_context: Set(0),
                    key_ref: Set(key_ref.to_owned()),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn upsert_trims_name_and_rejects_invalid_parameters() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_preset(&system, "preset", "shared key").await;

        let updated = system
            .upsert_agent_preset(parameter("  preset  ", None))
            .await
            .unwrap();
        assert_eq!(updated.name, "preset");
        assert_eq!(updated.description, "updated");
        assert_eq!(updated.network_error_retry, 3);
        assert_eq!(updated.server_error_retry, 2);
        assert_eq!(updated.malformed_output_retry, 1);
        assert_eq!(updated.cache_heartbeat_interval, 10);
        assert_eq!(updated.cache_heartbeat_minimal_context, 100);
        let stored = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_preset::Entity::find_by_id("preset")
                    .one(transaction)
                    .await
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.description, "updated");
        assert_eq!(stored.key_ref, "shared key");

        assert!(matches!(
            system.upsert_agent_preset(parameter(" \t", None)).await,
            Err(UpsertAgentPresetError::EmptyName)
        ));
        let mut zero_timeout = parameter("preset", None);
        zero_timeout.network_parameter.streaming_sse_timeout = 0;
        assert!(matches!(
            system.upsert_agent_preset(zero_timeout).await,
            Err(UpsertAgentPresetError::InvalidNetworkTimeout)
        ));
        let mut invalid_heartbeat = parameter("preset", None);
        invalid_heartbeat.cache_heartbeat_interval = -1;
        assert!(matches!(
            system.upsert_agent_preset(invalid_heartbeat).await,
            Err(UpsertAgentPresetError::InvalidCacheHeartbeatInterval)
        ));
        let mut invalid_heartbeat = parameter("preset", None);
        invalid_heartbeat.cache_heartbeat_minimal_context = -1;
        assert!(matches!(
            system.upsert_agent_preset(invalid_heartbeat).await,
            Err(UpsertAgentPresetError::InvalidCacheHeartbeatMinimalContext)
        ));
        assert!(matches!(
            system
                .upsert_agent_preset(parameter("preset", Some("")))
                .await,
            Err(UpsertAgentPresetError::EmptyKey)
        ));
        assert!(matches!(
            system
                .upsert_agent_preset(parameter("preset", Some("bad\nkey")))
                .await,
            Err(UpsertAgentPresetError::InvalidKey(_))
        ));
    }

    #[tokio::test]
    async fn list_agent_presets_sorts_by_name() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_preset(&system, "zeta", "key").await;
        insert_preset(&system, "alpha", "key").await;
        insert_preset(&system, "middle", "key").await;

        let presets = system.list_agent_presets().await.unwrap();
        assert_eq!(
            presets
                .iter()
                .map(|preset| preset.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "middle", "zeta"]
        );
    }

    #[tokio::test]
    async fn delete_trims_name_and_rejects_empty_names() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_preset(&system, "preset", "shared key").await;
        insert_preset(&system, "other", "shared key").await;

        assert!(matches!(
            system.delete_agent_preset(" \n").await,
            Err(DeleteAgentPresetError::EmptyName)
        ));
        let deleted = system.delete_agent_preset("  preset  ").await.unwrap();
        assert_eq!(deleted.name, "preset");
        assert!(matches!(
            system.delete_agent_preset("  missing  ").await,
            Err(DeleteAgentPresetError::NotFound { name }) if name == "missing"
        ));

        let remaining = system.list_agent_presets().await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "other");
    }
}
