use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    EntityTrait, TransactionError,
};
use thiserror::Error;

use crate::{
    service::{
        agent_actor::{AgentActorState, SpawnAgentActorError, spawn_agent_actor},
        agent_event_hub::{AgentEvent, InboxMediaVO, InboxVO, PublishError},
        persistence::entity,
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest, SystemShuttingDown},
    types::{AbstractMessageType, AbstractUserMessage},
};

impl System {
    /// 向指定 Agent 发送消息
    ///
    /// 若指定 Agent 存在且不处于归档状态，则向指定 Agent 的 inbox 插入一条用户消息。
    /// 然后，若该 Agent 的 Actor 离线，则尝试启动该 Agent 的 Actor ，同一时刻一个 Agent 只能有一个在线的 Actor 。
    ///
    /// `previews` 必须与 `user_message.media_list` 等长并按位置对应，`None` 表示对应媒体没有预览。
    pub async fn message_agent(
        &self,
        agent_id: &str,
        user_message: AbstractUserMessage,
        previews: Vec<Option<Vec<u8>>>,
    ) -> Result<(), MessageAgentError> {
        self.shutdown_guard()?;
        if previews.len() != user_message.media_list.len() {
            return Err(MessageAgentError::PreviewCountMismatch {
                expected: user_message.media_list.len(),
                actual: previews.len(),
            });
        }

        // Agent 锁串行化 inbox 写入和 actor_running 抢占；事件锁保证事件顺序与事务提交顺序一致。
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::AgentEventHub {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::ServerEventHub,
            ])
            .await;

        let agent_id = agent_id.to_owned();
        let agent_id_for_transaction = agent_id.clone();
        let AbstractUserMessage { text, media_list } = user_message;
        let created_at = chrono::Utc::now().timestamp_millis();

        let (inbox, media_list, agent) = self
            .persistence
            .transaction(async |transaction| {
                let agent = entity::agent::Entity::find_by_id(agent_id_for_transaction.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| MessageAgentError::AgentNotFound {
                        agent_id: agent_id_for_transaction.clone(),
                    })?;
                if agent.archived {
                    return Err(MessageAgentError::AgentArchived {
                        agent_id: agent_id_for_transaction.clone(),
                    });
                }

                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set(agent_id_for_transaction.clone()),
                    message_type: Set(AbstractMessageType::User.to_string()),
                    text: Set(Some(text)),
                    created_at: Set(created_at),
                }
                .insert(transaction)
                .await?;

                let mut media_models = Vec::with_capacity(media_list.len());
                for (position, (media, preview)) in media_list.into_iter().zip(previews).enumerate()
                {
                    let model = entity::agent_inbox_media::ActiveModel {
                        id: Set(uuid::Uuid::new_v4().to_string()),
                        inbox_id: Set(inbox.id),
                        position: Set(position as i64),
                        mime: Set(media.mime),
                        blob: Set(media.blob),
                        preview_blob: Set(preview),
                    }
                    .insert(transaction)
                    .await?;
                    media_models.push(model);
                }

                // 只有本次调用将 actor_running 从 false 改为 true 时，才由它负责启动 Actor。
                // 新 Actor 在 claim 的同一事务中初始化；恢复已有状态时不得覆盖为 Running。
                let agent = if agent.actor_running {
                    None
                } else {
                    let is_new_actor = agent.actor_state == AgentActorState::NoActor.to_string();
                    let actor_state = if is_new_actor {
                        AgentActorState::Running.to_string()
                    } else {
                        agent.actor_state.clone()
                    };
                    let error = if is_new_actor {
                        None
                    } else {
                        agent.error.clone()
                    };
                    Some(
                        entity::agent::ActiveModel {
                            id: Set(agent.id),
                            actor_running: Set(true),
                            actor_state: Set(actor_state),
                            error: Set(error),
                            ..Default::default()
                        }
                        .update(transaction)
                        .await?,
                    )
                };

                Ok((inbox, media_models, agent))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    MessageAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        let publish_result = self
            .agent_event_hub
            .publish(
                &agent_id,
                AgentEvent::NewInbox {
                    inbox: InboxVO {
                        id: inbox.id,
                        agent_id: inbox.agent_id,
                        message_type: AbstractMessageType::User,
                        text: inbox.text,
                        created_at: inbox.created_at,
                        medias: media_list
                            .into_iter()
                            .map(|media| InboxMediaVO {
                                id: media.id,
                                inbox_id: media.inbox_id,
                                position: media.position,
                                mime: media.mime,
                                size: media.blob.len() as u64,
                                has_preview: media.preview_blob.is_some(),
                            })
                            .collect(),
                    },
                },
            )
            .await;

        if let Some(agent) = agent {
            spawn_agent_actor(self.clone(), agent_id)?;
            self.server_event_hub.publish(ServerEvent::AgentUpdate {
                agent: agent.into(),
            });
        }

        // 即使发布 inbox 事件失败，也已经完成必要的 Actor 启动，避免 actor_running 被永久占用。
        publish_result?;
        Ok(())
    }
}

#[derive(Error, Debug)]
pub enum MessageAgentError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error("preview count {actual} does not match media count {expected}")]
    PreviewCountMismatch { expected: usize, actual: usize },
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToPublishAgentEvent(#[from] PublishError),
    #[error(transparent)]
    FailToSpawnAgentActor(#[from] SpawnAgentActorError),
}

#[cfg(test)]
mod tests {
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait, QueryOrder};

    use super::MessageAgentError;
    use crate::{
        service::{
            agent_actor::AgentActorState,
            agent_event_hub::AgentEvent,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
        types::{AbstractMedia, AbstractUserMessage},
    };

    async fn system_with_running_agent() -> (tempfile::TempDir, System) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("message_agent.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        let system = System::new(&format!("sqlite://{path}?mode=rwc"))
            .await
            .unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("agent".to_owned()),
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
                    key_ref: Set("unused".to_owned()),
                    actor_running: Set(true),
                    archived: Set(false),
                    actor_state: Set(AgentActorState::Running.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
        system
            .agent_event_hub()
            .create_topic("agent")
            .await
            .unwrap();
        (directory, system)
    }

    #[tokio::test]
    async fn stores_previews_and_reports_them_in_the_inbox_event() {
        let (_directory, system) = system_with_running_agent().await;
        let mut events = system.agent_event_hub().subscribe("agent").await.unwrap();

        system
            .message_agent(
                "agent",
                AbstractUserMessage {
                    text: "media".to_owned(),
                    media_list: vec![
                        AbstractMedia {
                            mime: "image/png".to_owned(),
                            blob: vec![1],
                        },
                        AbstractMedia {
                            mime: "image/jpeg".to_owned(),
                            blob: vec![2],
                        },
                    ],
                },
                vec![Some(vec![9, 8]), None],
            )
            .await
            .unwrap();

        let media = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox_media::Entity::find()
                    .order_by_asc(entity::agent_inbox_media::Column::Position)
                    .all(transaction)
                    .await
            })
            .await
            .unwrap();
        assert_eq!(media.len(), 2);
        assert_eq!(media[0].preview_blob, Some(vec![9, 8]));
        assert_eq!(media[1].preview_blob, None);

        let AgentEvent::NewInbox { inbox } = events.try_recv().unwrap() else {
            panic!("expected a new inbox event");
        };
        assert_eq!(
            inbox
                .medias
                .iter()
                .map(|media| media.has_preview)
                .collect::<Vec<_>>(),
            vec![true, false]
        );
    }

    #[tokio::test]
    async fn rejects_a_preview_count_mismatch_without_writing() {
        let (_directory, system) = system_with_running_agent().await;

        assert!(matches!(
            system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: "media".to_owned(),
                        media_list: vec![AbstractMedia {
                            mime: "image/png".to_owned(),
                            blob: vec![1],
                        }],
                    },
                    Vec::new(),
                )
                .await,
            Err(MessageAgentError::PreviewCountMismatch {
                expected: 1,
                actual: 0
            })
        ));

        let counts = system
            .persistence()
            .transaction(async |transaction| {
                Ok::<_, sea_orm::DbErr>((
                    entity::agent_inbox::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::agent_inbox_media::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                ))
            })
            .await
            .unwrap();
        assert_eq!(counts, (0, 0));
    }
}
