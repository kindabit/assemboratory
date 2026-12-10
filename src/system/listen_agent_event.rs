use std::collections::HashMap;

use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    TransactionError,
};
use serde::Serialize;
use thiserror::Error;
use tokio::sync::broadcast;

use crate::{
    service::{
        agent_event_hub::{
            AgentEvent, InboxMediaVO, InboxVO, MessageMediaVO, MessageVO, SubscribeError,
        },
        persistence::{derived::AsyncToolCallInfo, entity},
        tool_store::PendingInteraction,
    },
    system::{System, SystemLockRequest},
    types::AbstractMessageType,
};

const SNAPSHOT_MESSAGE_SIZE: i64 = 20;
const HISTORY_PAGE_SIZE: i64 = 20;

#[derive(Serialize)]
pub struct AgentSnapshot {
    pub message: Vec<MessageVO>,
    pub inbox: Vec<InboxVO>,
    #[serde(rename = "asyncToolCalls")]
    pub async_tool_calls: Vec<AsyncToolCallInfo>,
    pub interactions: Vec<PendingInteraction>,
}

impl System {
    /// 订阅特定 Agent 的事件
    pub async fn listen_agent_event(
        &self,
        agent_id: &str,
    ) -> Result<broadcast::Receiver<AgentEvent>, ListenAgentEventError> {
        Ok(self.agent_event_hub.subscribe(agent_id).await?)
    }

    /// 获取指定 Agent 的当前快照
    ///
    /// 快照包含 Agent 历史消息末尾的 [`SNAPSHOT_MESSAGE_SIZE`] 条消息和收件箱里的所有内容
    pub async fn get_agent_snapshot(
        &self,
        agent_id: &str,
    ) -> Result<AgentSnapshot, GetAgentSnapshotError> {
        let _locks = self
            .locks
            .acquire_locks([SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            }])
            .await;
        let agent_id = agent_id.to_owned();
        let (message, inbox) = self
            .persistence
            .transaction(async |transaction| {
                entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| GetAgentSnapshotError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;

                let message =
                    load_message_page(transaction, agent_id.as_str(), None, SNAPSHOT_MESSAGE_SIZE)
                        .await?;
                let inbox = load_inbox(transaction, agent_id.as_str()).await?;
                Ok((message, inbox))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    GetAgentSnapshotError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        let async_tool_calls = self
            .async_tool_supervisor()
            .get_async_tool_executions(&agent_id)
            .await
            .map_err(GetAgentSnapshotError::FailToGetAsyncToolCalls)?;
        let interactions = self.list_tool_interactions(&agent_id).await;
        Ok(AgentSnapshot {
            message,
            inbox,
            async_tool_calls,
            interactions,
        })
    }

    /// 获取指定 Agent 的特定消息之前的一页历史
    ///
    /// 用于获取更早的历史消息，每一页的大小为 [`HISTORY_PAGE_SIZE`]
    pub async fn get_agent_history(
        &self,
        agent_id: &str,
        message_id: i64,
    ) -> Result<Vec<MessageVO>, GetAgentHistoryError> {
        let _locks = self
            .locks
            .acquire_locks([SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            }])
            .await;
        let agent_id = agent_id.to_owned();
        self.persistence
            .transaction(async |transaction| {
                entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| GetAgentHistoryError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;

                Ok(load_message_page(
                    transaction,
                    agent_id.as_str(),
                    Some(message_id),
                    HISTORY_PAGE_SIZE,
                )
                .await?)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    GetAgentHistoryError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }
}

async fn load_message_page(
    transaction: &DatabaseTransaction,
    agent_id: &str,
    before_message_id: Option<i64>,
    page_size: i64,
) -> Result<Vec<MessageVO>, sea_orm::DbErr> {
    let mut query = entity::agent_message::Entity::find()
        .filter(entity::agent_message::Column::AgentId.eq(agent_id));
    if let Some(message_id) = before_message_id {
        query = query.filter(entity::agent_message::Column::Id.lt(message_id));
    }
    let mut messages = query
        .order_by_desc(entity::agent_message::Column::Id)
        .limit(page_size as u64)
        .all(transaction)
        .await?;
    messages.reverse();

    let message_ids: Vec<_> = messages.iter().map(|message| message.id).collect();
    let media_models = if message_ids.is_empty() {
        Vec::new()
    } else {
        entity::agent_message_media::Entity::find()
            .filter(entity::agent_message_media::Column::MessageId.is_in(message_ids))
            .order_by_asc(entity::agent_message_media::Column::MessageId)
            .order_by_asc(entity::agent_message_media::Column::Position)
            .all(transaction)
            .await?
    };
    let mut media_by_message: HashMap<i64, Vec<entity::agent_message_media::Model>> =
        HashMap::new();
    for media in media_models {
        media_by_message
            .entry(media.message_id)
            .or_default()
            .push(media);
    }

    Ok(messages
        .into_iter()
        .map(|message| {
            let message_type = AbstractMessageType::from_string(&message.message_type)
                .unwrap_or_else(|| panic!("unknown message type: {}", message.message_type));
            let media = media_by_message.remove(&message.id).unwrap_or_default();
            MessageVO {
                id: message.id,
                agent_id: message.agent_id,
                message_type,
                text: message.text,
                tool_call_id: message.tool_call_id,
                tool_name: message.tool_name,
                tool_arguments: message.tool_arguments,
                async_tool_execution_id: message.async_tool_execution_id,
                created_at: message.created_at,
                medias: media
                    .into_iter()
                    .map(|media| MessageMediaVO {
                        id: media.id,
                        message_id: media.message_id,
                        position: media.position,
                        mime: media.mime,
                        size: media.blob.len() as u64,
                        has_preview: media.preview_blob.is_some(),
                    })
                    .collect(),
            }
        })
        .collect())
}

async fn load_inbox(
    transaction: &DatabaseTransaction,
    agent_id: &str,
) -> Result<Vec<InboxVO>, sea_orm::DbErr> {
    let inbox_models = entity::agent_inbox::Entity::find()
        .filter(entity::agent_inbox::Column::AgentId.eq(agent_id))
        .order_by_asc(entity::agent_inbox::Column::Id)
        .all(transaction)
        .await?;
    let inbox_ids: Vec<_> = inbox_models.iter().map(|inbox| inbox.id).collect();
    let media_models = if inbox_ids.is_empty() {
        Vec::new()
    } else {
        entity::agent_inbox_media::Entity::find()
            .filter(entity::agent_inbox_media::Column::InboxId.is_in(inbox_ids))
            .order_by_asc(entity::agent_inbox_media::Column::InboxId)
            .order_by_asc(entity::agent_inbox_media::Column::Position)
            .all(transaction)
            .await?
    };
    let mut media_by_inbox: HashMap<i64, Vec<entity::agent_inbox_media::Model>> = HashMap::new();
    for media in media_models {
        media_by_inbox
            .entry(media.inbox_id)
            .or_default()
            .push(media);
    }

    Ok(inbox_models
        .into_iter()
        .map(|inbox| {
            let message_type = AbstractMessageType::from_string(&inbox.message_type)
                .unwrap_or_else(|| panic!("unknown message type: {}", inbox.message_type));
            let media = media_by_inbox.remove(&inbox.id).unwrap_or_default();
            InboxVO {
                id: inbox.id,
                agent_id: inbox.agent_id,
                cut_in: inbox.cut_in,
                message_type,
                text: inbox.text,
                async_tool_execution_id: inbox.async_tool_execution_id,
                created_at: inbox.created_at,
                medias: media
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
            }
        })
        .collect())
}

#[derive(Error, Debug)]
pub enum ListenAgentEventError {
    #[error(transparent)]
    FailToSubscribeAgentEvent(#[from] SubscribeError),
}

#[derive(Error, Debug)]
pub enum GetAgentSnapshotError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToGetAsyncToolCalls(
        #[from] crate::service::async_tool_supervisor::GetAsyncToolExecutionsError,
    ),
}

#[derive(Error, Debug)]
pub enum GetAgentHistoryError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use sea_orm::{
        ActiveModelTrait,
        ActiveValue::{NotSet, Set},
    };

    use super::{GetAgentHistoryError, GetAgentSnapshotError};
    use crate::{
        service::{
            agent_actor::AgentActorState,
            persistence::entity,
            provider_store::types::{Format, Preset},
            tool_store::{Interaction, InteractionResult},
        },
        system::System,
    };

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("listen_agent_event.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    async fn insert_agent(system: &System, agent_id: &str) {
        let agent_id = agent_id.to_owned();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(agent_id),
                    parent_id: Set(None),
                    name: Set("test agent".to_owned()),
                    session_id: Set("test-session".to_owned()),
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
                    context_size: Set(0),
                    latest_tps: Set(0),
                    latest_cache_hit_rate: Set(0.0),
                    cache_heartbeat_interval: Set(0),
                    cache_heartbeat_minimal_context: Set(0),
                    last_inference_request_time: Set(None),
                    last_cache_heartbeat_time: Set(None),
                    max_cache_heartbeat_time: Set(None),
                    initial_tools: Set(serde_json::json!([])),
                    cwd: Set(std::env::current_dir()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()),
                    auto_mode: Set(false),
                    key_ref: Set("unused".to_owned()),
                    actor_running: Set(false),
                    archived: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn snapshot_and_history_include_ordered_messages_and_media() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "agent").await;
        system
            .agent_event_hub()
            .create_topic("agent")
            .await
            .unwrap();

        let (message_ids, inbox_id) = system
            .persistence()
            .transaction(async |transaction| {
                let mut message_ids = Vec::new();
                for index in 0..45 {
                    let message = entity::agent_message::ActiveModel {
                        id: NotSet,
                        agent_id: Set("agent".to_owned()),
                        message_type: Set("User".to_owned()),
                        text: Set(Some(format!("message {index}"))),
                        tool_call_id: Set(None),
                        tool_name: Set(None),
                        tool_arguments: Set(None),
                        async_tool_execution_id: Set(None),
                        created_at: Set(index),
                    }
                    .insert(transaction)
                    .await?;
                    if index == 44 {
                        for (position, blob) in [(1, vec![3, 4, 5]), (0, vec![1, 2])] {
                            entity::agent_message_media::ActiveModel {
                                id: Set(format!("message-media-{position}")),
                                message_id: Set(message.id),
                                position: Set(position),
                                mime: Set("text/plain".to_owned()),
                                blob: Set(blob),
                                preview_blob: Set((position == 0).then_some(vec![9])),
                            }
                            .insert(transaction)
                            .await?;
                        }
                    }
                    message_ids.push(message.id);
                }

                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    cut_in: Set(false),
                    message_type: Set("User".to_owned()),
                    text: Set(Some("inbox".to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(45),
                }
                .insert(transaction)
                .await?;
                for (position, blob) in [(1, vec![6]), (0, vec![7, 8])] {
                    entity::agent_inbox_media::ActiveModel {
                        id: Set(format!("inbox-media-{position}")),
                        inbox_id: Set(inbox.id),
                        position: Set(position),
                        mime: Set("text/plain".to_owned()),
                        blob: Set(blob),
                        preview_blob: Set(None),
                    }
                    .insert(transaction)
                    .await?;
                }
                Ok::<_, sea_orm::DbErr>((message_ids, inbox.id))
            })
            .await
            .unwrap();

        let snapshot = system.get_agent_snapshot("agent").await.unwrap();
        let snapshot_ids: Vec<_> = snapshot.message.iter().map(|message| message.id).collect();
        assert_eq!(snapshot_ids, message_ids[25..]);
        let latest_media = &snapshot.message.last().unwrap().medias;
        assert_eq!(
            latest_media
                .iter()
                .map(|media| media.position)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            latest_media
                .iter()
                .map(|media| media.size)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(latest_media[0].has_preview);
        assert!(!latest_media[1].has_preview);

        assert_eq!(snapshot.inbox.len(), 1);
        assert_eq!(snapshot.inbox[0].id, inbox_id);
        assert_eq!(snapshot.inbox[0].text.as_deref(), Some("inbox"));
        assert_eq!(
            snapshot.inbox[0]
                .medias
                .iter()
                .map(|media| media.position)
                .collect::<Vec<_>>(),
            [0, 1]
        );

        let history = system
            .get_agent_history("agent", message_ids[25])
            .await
            .unwrap();
        let history_ids: Vec<_> = history.iter().map(|message| message.id).collect();
        assert_eq!(history_ids, message_ids[5..25]);

        let earliest = system
            .get_agent_history("agent", message_ids[5])
            .await
            .unwrap();
        let earliest_ids: Vec<_> = earliest.iter().map(|message| message.id).collect();
        assert_eq!(earliest_ids, message_ids[..5]);
        assert!(
            system
                .get_agent_history("agent", message_ids[0])
                .await
                .unwrap()
                .is_empty()
        );
        assert!(system.listen_agent_event("agent").await.is_ok());
    }

    #[tokio::test]
    async fn snapshot_lists_pending_tool_interactions() {
        let system = System::new("sqlite::memory:").await.unwrap();
        insert_agent(&system, "agent").await;
        system
            .agent_event_hub()
            .create_topic("agent")
            .await
            .unwrap();

        let (interaction_id, response) = system
            .tool_store()
            .register_interaction_for_test(
                &system,
                "agent",
                Interaction::Approval {
                    message: "run shell".to_owned(),
                },
            )
            .await;
        let snapshot = system.get_agent_snapshot("agent").await.unwrap();
        assert_eq!(snapshot.interactions.len(), 1);
        assert_eq!(snapshot.interactions[0].interaction_id, interaction_id);
        assert!(matches!(
            &snapshot.interactions[0].interaction,
            Interaction::Approval { message } if message == "run shell"
        ));

        system
            .resolve_tool_interaction(
                "agent",
                interaction_id,
                InteractionResult::Approval {
                    is_approved: true,
                    reject_reason: String::new(),
                },
            )
            .await
            .unwrap();
        assert!(response.await.is_ok());
        assert!(
            system
                .get_agent_snapshot("agent")
                .await
                .unwrap()
                .interactions
                .is_empty()
        );
    }

    #[tokio::test]
    async fn missing_agent_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();

        assert!(system.listen_agent_event("missing").await.is_err());
        assert!(matches!(
            system.get_agent_snapshot("missing").await,
            Err(GetAgentSnapshotError::AgentNotFound { agent_id }) if agent_id == "missing"
        ));
        assert!(matches!(
            system.get_agent_history("missing", 1).await,
            Err(GetAgentHistoryError::AgentNotFound { agent_id }) if agent_id == "missing"
        ));
    }
}
