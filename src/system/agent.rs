//! Agent 的生命周期
//!
//! 创建后： actor_running=false & actor_state=NoActor & archived=false
//! 运行中： actor_running=true & actor_state!=NoActor & archived=false
//! 归档后： actor_running=false & actor_state=NoActor & archived=true

use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter, TransactionError,
};
use thiserror::Error;

use crate::{
    service::{
        agent_actor::AgentActorState,
        agent_command_hub::CreateQueueError,
        agent_event_hub::CreateTopicError,
        persistence::{derived::AgentSanitized, entity},
        secret_store,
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

    /// 归档指定 Agent
    ///
    /// 被归档 Agent 必须 actor_running=false 并且 actor_state=NoActor
    pub async fn archive_agent(&self, agent_id: &str) -> Result<AgentSanitized, ArchiveAgentError> {
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::ServerEventHub,
            ])
            .await;
        let agent_id = agent_id.to_owned();
        let model = self
            .persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| ArchiveAgentError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                if model.archived {
                    return Err(ArchiveAgentError::AgentArchived {
                        agent_id: agent_id.clone(),
                    });
                }
                if model.actor_running || model.actor_state != AgentActorState::NoActor.to_string()
                {
                    return Err(ArchiveAgentError::AgentRunning {
                        agent_id: agent_id.clone(),
                    });
                }

                entity::agent::ActiveModel {
                    id: Set(model.id),
                    archived: Set(true),
                    ..Default::default()
                }
                .update(transaction)
                .await
                .map_err(ArchiveAgentError::FailToAccessDatabase)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    ArchiveAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.server_event_hub.publish(ServerEvent::AgentUpdate {
            agent: model.clone().into(),
        });
        Ok(model.into())
    }

    /// 取消归档 Agent
    ///
    /// Agent 必须 archived=true 、 actor_running=false 并且 actor_state=NoActor
    pub async fn unarchive_agent(
        &self,
        agent_id: &str,
    ) -> Result<AgentSanitized, UnarchiveAgentError> {
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::ServerEventHub,
            ])
            .await;
        let agent_id = agent_id.to_owned();
        let model = self
            .persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| UnarchiveAgentError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                if !model.archived {
                    return Err(UnarchiveAgentError::AgentNotArchived {
                        agent_id: agent_id.clone(),
                    });
                }
                if model.actor_running || model.actor_state != AgentActorState::NoActor.to_string()
                {
                    return Err(UnarchiveAgentError::AgentRunning {
                        agent_id: agent_id.clone(),
                    });
                }

                entity::agent::ActiveModel {
                    id: Set(model.id),
                    archived: Set(false),
                    ..Default::default()
                }
                .update(transaction)
                .await
                .map_err(UnarchiveAgentError::FailToAccessDatabase)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    UnarchiveAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.server_event_hub.publish(ServerEvent::AgentUpdate {
            agent: model.clone().into(),
        });
        Ok(model.into())
    }

    /// 删除 Agent
    ///
    /// 被删除的 Agent 必须已归档，删除 Agent 的同时删除连带历史消息并在 key 无人使用时从操作系统 keyring 中删除该 key
    pub async fn delete_agent(&self, agent_id: &str) -> Result<AgentSanitized, DeleteAgentError> {
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::SecretStoreTransaction,
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::AgentCommandHub {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::AgentEventHub {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::ServerEventHub,
            ])
            .await;
        let agent_id = agent_id.to_owned();
        let (model, obsolete_key_ref) = self
            .persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| DeleteAgentError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                if !model.archived {
                    return Err(DeleteAgentError::AgentNotArchived {
                        agent_id: agent_id.clone(),
                    });
                }

                let inbox_ids: Vec<_> = entity::agent_inbox::Entity::find()
                    .filter(entity::agent_inbox::Column::AgentId.eq(agent_id.as_str()))
                    .all(transaction)
                    .await?
                    .into_iter()
                    .map(|inbox| inbox.id)
                    .collect();
                if !inbox_ids.is_empty() {
                    entity::agent_inbox_media::Entity::delete_many()
                        .filter(entity::agent_inbox_media::Column::InboxId.is_in(inbox_ids))
                        .exec(transaction)
                        .await?;
                }
                entity::agent_inbox::Entity::delete_many()
                    .filter(entity::agent_inbox::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;

                let message_ids: Vec<_> = entity::agent_message::Entity::find()
                    .filter(entity::agent_message::Column::AgentId.eq(agent_id.as_str()))
                    .all(transaction)
                    .await?
                    .into_iter()
                    .map(|message| message.id)
                    .collect();
                if !message_ids.is_empty() {
                    entity::agent_message_media::Entity::delete_many()
                        .filter(entity::agent_message_media::Column::MessageId.is_in(message_ids))
                        .exec(transaction)
                        .await?;
                }

                // 消息和异步工具执行相互引用，先断开消息侧的可空外键再按依赖顺序删除。
                entity::agent_message::Entity::update_many()
                    .set(entity::agent_message::ActiveModel {
                        async_tool_execution_id: Set(None),
                        ..Default::default()
                    })
                    .filter(entity::agent_message::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;
                entity::async_tool_execution::Entity::delete_many()
                    .filter(entity::async_tool_execution::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;
                entity::tool_execution::Entity::delete_many()
                    .filter(entity::tool_execution::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;
                entity::agent_message::Entity::delete_many()
                    .filter(entity::agent_message::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;
                entity::agent::Entity::delete_by_id(agent_id.as_str())
                    .exec(transaction)
                    .await?;

                let key_ref = model.key_ref.clone();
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
                    DeleteAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.agent_event_hub.remove_topic(&model.id).await;
        self.agent_command_hub.remove_queue(&model.id).await;
        self.server_event_hub.publish(ServerEvent::AgentDelete {
            agent_id: model.id.clone(),
        });

        // 数据库删除已提交，即使凭据清理失败也不能留下仍可访问的 Agent Hub 或锁对象。
        let delete_key_result = if let Some(key_ref) = obsolete_key_ref {
            secret_store::delete(&key_ref).await
        } else {
            Ok(())
        };
        self.locks.remove_agent_locks(&model.id).await;
        delete_key_result?;
        Ok(model.into())
    }

    /// 获取所有 Agent
    pub async fn list_agents(&self) -> Result<Vec<AgentSanitized>, ListAgentsError> {
        let models = self
            .persistence
            .transaction(async |transaction| entity::agent::Entity::find().all(transaction).await)
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    ListAgentsError::FailToAccessDatabase(error)
                }
            })?;
        Ok(models.into_iter().map(AgentSanitized::from).collect())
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

#[derive(Error, Debug)]
pub enum ArchiveAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error("agent {agent_id} has a running actor")]
    AgentRunning { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum UnarchiveAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is not archived")]
    AgentNotArchived { agent_id: String },
    #[error("agent {agent_id} has a running actor")]
    AgentRunning { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum DeleteAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is not archived")]
    AgentNotArchived { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToDeleteKey(#[from] secret_store::DeleteError),
}

#[derive(Error, Debug)]
pub enum ListAgentsError {
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use sea_orm::{
        ActiveModelTrait,
        ActiveValue::{NotSet, Set},
        EntityTrait,
    };

    use super::{ArchiveAgentError, DeleteAgentError, UnarchiveAgentError};
    use crate::{
        service::{
            agent_actor::AgentActorState,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
    };

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("agent.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    async fn insert_agent(
        system: &System,
        id: &str,
        actor_running: bool,
        actor_state: AgentActorState,
        archived: bool,
    ) {
        let id = id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(id.clone()),
                    name: Set("test agent".to_owned()),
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
                    key_ref: Set("shared key".to_owned()),
                    actor_running: Set(actor_running),
                    archived: Set(archived),
                    actor_state: Set(actor_state.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
        system.agent_event_hub().create_topic(&id).await.unwrap();
        system.agent_command_hub().create_queue(&id).await.unwrap();
    }

    async fn insert_shared_key_preset(system: &System) {
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_preset::ActiveModel {
                    name: Set("shared key preset".to_owned()),
                    description: Set(String::new()),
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
                    key_ref: Set("shared key".to_owned()),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
    }

    async fn stored_agent(system: &System, id: &str) -> entity::agent::Model {
        let id = id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::Entity::find_by_id(id).one(transaction).await
            })
            .await
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn archive_unarchive_and_list_agents() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "offline", false, AgentActorState::NoActor, false).await;
        insert_agent(&system, "running", true, AgentActorState::Running, false).await;

        assert!(matches!(
            system.delete_agent("offline").await,
            Err(DeleteAgentError::AgentNotArchived { .. })
        ));
        assert!(matches!(
            system.archive_agent("running").await,
            Err(ArchiveAgentError::AgentRunning { .. })
        ));

        let archived = system.archive_agent("offline").await.unwrap();
        assert!(archived.archived);
        assert!(stored_agent(&system, "offline").await.archived);
        assert!(matches!(
            system.archive_agent("offline").await,
            Err(ArchiveAgentError::AgentArchived { .. })
        ));

        let agents = system.list_agents().await.unwrap();
        assert_eq!(agents.len(), 2);
        assert!(
            agents
                .iter()
                .any(|agent| agent.id == "offline" && agent.archived)
        );
        assert!(
            agents
                .iter()
                .any(|agent| agent.id == "running" && !agent.archived)
        );

        let unarchived = system.unarchive_agent("offline").await.unwrap();
        assert!(!unarchived.archived);
        assert!(!stored_agent(&system, "offline").await.archived);
        assert!(matches!(
            system.unarchive_agent("offline").await,
            Err(UnarchiveAgentError::AgentNotArchived { .. })
        ));
        assert!(matches!(
            system.archive_agent("missing").await,
            Err(ArchiveAgentError::AgentNotFound { .. })
        ));
    }

    #[tokio::test]
    async fn delete_agent_removes_history_and_facilities() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;
        insert_agent(&system, "archived", false, AgentActorState::NoActor, true).await;
        system
            .persistence()
            .transaction(async |transaction| {
                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("archived".to_owned()),
                    message_type: Set("User".to_owned()),
                    text: Set(Some("inbox".to_owned())),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::agent_inbox_media::ActiveModel {
                    id: Set("inbox media".to_owned()),
                    inbox_id: Set(inbox.id),
                    position: Set(0),
                    mime: Set("text/plain".to_owned()),
                    blob: Set(vec![1]),
                    preview_blob: Set(None),
                }
                .insert(transaction)
                .await?;

                let message = entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set("archived".to_owned()),
                    message_type: Set("ToolCall".to_owned()),
                    text: Set(None),
                    tool_call_id: Set(Some("call".to_owned())),
                    tool_name: Set(Some("tool".to_owned())),
                    tool_arguments: Set(Some("{}".to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::agent_message_media::ActiveModel {
                    id: Set("message media".to_owned()),
                    message_id: Set(message.id),
                    position: Set(0),
                    mime: Set("text/plain".to_owned()),
                    blob: Set(vec![2]),
                    preview_blob: Set(None),
                }
                .insert(transaction)
                .await?;
                entity::tool_execution::ActiveModel {
                    id: Set("tool execution".to_owned()),
                    message_id: Set(message.id),
                    agent_id: Set("archived".to_owned()),
                    started_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::async_tool_execution::ActiveModel {
                    id: Set("async execution".to_owned()),
                    tool_execution_id: Set("tool execution".to_owned()),
                    agent_id: Set("archived".to_owned()),
                }
                .insert(transaction)
                .await?;
                entity::agent_message::ActiveModel {
                    id: Set(message.id),
                    async_tool_execution_id: Set(Some("async execution".to_owned())),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok::<_, sea_orm::DbErr>(())
            })
            .await
            .unwrap();

        let deleted = system.delete_agent("archived").await.unwrap();
        assert_eq!(deleted.id, "archived");
        assert!(deleted.archived);
        assert!(
            system
                .agent_event_hub()
                .subscribe("archived")
                .await
                .is_err()
        );
        assert!(system.agent_command_hub().queue("archived").await.is_none());
        assert!(system.list_agents().await.unwrap().is_empty());

        let remaining = system
            .persistence()
            .transaction(async |transaction| {
                Ok::<_, sea_orm::DbErr>((
                    entity::agent::Entity::find().all(transaction).await?.len(),
                    entity::agent_inbox::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::agent_inbox_media::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::agent_message::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::agent_message_media::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::tool_execution::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::async_tool_execution::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                ))
            })
            .await
            .unwrap();
        assert_eq!(remaining, (0, 0, 0, 0, 0, 0, 0));
        assert!(
            !system
                .locks
                .agent_transaction_locks
                .contains_key("archived")
                .await
        );
        assert!(
            !system
                .locks
                .agent_command_hub_locks
                .contains_key("archived")
                .await
        );
        assert!(
            !system
                .locks
                .agent_event_hub_locks
                .contains_key("archived")
                .await
        );
        assert!(matches!(
            system.delete_agent("archived").await,
            Err(DeleteAgentError::AgentNotFound { .. })
        ));
    }
}
