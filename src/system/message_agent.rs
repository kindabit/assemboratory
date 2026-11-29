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
    system::{System, SystemLockRequest},
    types::{AbstractMessageType, AbstractUserMessage},
};

impl System {
    /// 向指定 Agent 发送消息
    ///
    /// 若指定 Agent 存在且不处于归档状态，则向指定 Agent 的 inbox 插入一条用户消息。
    /// 然后，若该 Agent 的 Actor 离线，则尝试启动该 Agent 的 Actor ，同一时刻一个 Agent 只能有一个在线的 Actor 。
    pub async fn message_agent(
        &self,
        agent_id: &str,
        user_message: AbstractUserMessage,
    ) -> Result<(), MessageAgentError> {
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
                for (position, media) in media_list.into_iter().enumerate() {
                    let model = entity::agent_inbox_media::ActiveModel {
                        id: Set(uuid::Uuid::new_v4().to_string()),
                        inbox_id: Set(inbox.id),
                        position: Set(position as i64),
                        mime: Set(media.mime),
                        blob: Set(media.blob),
                        preview_blob: Set(None),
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
