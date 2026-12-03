use std::collections::HashMap;

use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
};

use crate::{
    service::{
        agent_event_hub::{AgentEvent, MessageMediaVO, MessageVO},
        persistence::entity,
    },
    system::{System, SystemLockRequest},
    types::AbstractMessageType,
};

use super::error::{ActorFatalError, flatten_transaction};

pub(super) async fn load_message_models(
    system: &System,
    agent_id: &str,
) -> Result<Vec<entity::agent_message::Model>, ActorFatalError> {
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
                let messages = entity::agent_message::Entity::find()
                    .filter(entity::agent_message::Column::AgentId.eq(agent_id.as_str()))
                    .order_by_asc(entity::agent_message::Column::Id)
                    .all(transaction)
                    .await?;
                Ok(messages)
            })
            .await,
    )
}

pub(super) fn message_type(message: &entity::agent_message::Model) -> Option<AbstractMessageType> {
    AbstractMessageType::from_string(&message.message_type)
}

pub(super) fn message_to_vo(
    message: entity::agent_message::Model,
    media: Vec<entity::agent_message_media::Model>,
) -> MessageVO {
    let message_type = message_type(&message)
        .unwrap_or_else(|| panic!("unknown message type: {}", message.message_type));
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
}

#[derive(Clone, Copy)]
pub(super) enum InboxMovePolicy {
    /// 任意 User 都能让整批 inbox 消息进入历史。
    AnyUser,
    /// 只有要求插队的 User 才能让整批 inbox 消息进入历史。
    CutInUser,
}

pub(super) async fn move_inbox_if_user_exists(
    system: &System,
    agent_id: &str,
    policy: InboxMovePolicy,
) -> Result<bool, ActorFatalError> {
    let _locks = system
        .locks()
        .acquire_locks([
            SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            },
            SystemLockRequest::AgentEventHub {
                agent_id: agent_id.to_owned(),
            },
        ])
        .await;
    let agent_id_for_transaction = agent_id.to_owned();
    let moved = flatten_transaction(
        system
            .persistence()
            .transaction(async |transaction| {
                let mut inbox_messages = entity::agent_inbox::Entity::find()
                    .filter(
                        entity::agent_inbox::Column::AgentId.eq(agent_id_for_transaction.as_str()),
                    )
                    .order_by_asc(entity::agent_inbox::Column::Id)
                    .all(transaction)
                    .await?;
                if !inbox_messages.iter().any(|inbox| {
                    inbox.message_type == AbstractMessageType::User.to_string()
                        && match policy {
                            InboxMovePolicy::AnyUser => true,
                            InboxMovePolicy::CutInUser => inbox.cut_in,
                        }
                }) {
                    return Ok(None);
                }

                for inbox in &inbox_messages {
                    if !matches!(
                        AbstractMessageType::from_string(&inbox.message_type),
                        Some(AbstractMessageType::System | AbstractMessageType::User)
                    ) {
                        return Err(ActorFatalError::InvariantViolated(format!(
                            "inbox {} has invalid message type {}",
                            inbox.id, inbox.message_type
                        )));
                    }
                }
                // System 集中在前，User 集中在后；稳定排序保留同类消息的 inbox.id 顺序。
                inbox_messages.sort_by_key(|inbox| {
                    if inbox.message_type == AbstractMessageType::System.to_string() {
                        0
                    } else {
                        1
                    }
                });

                let inbox_ids: Vec<_> = inbox_messages.iter().map(|inbox| inbox.id).collect();
                let media_models = entity::agent_inbox_media::Entity::find()
                    .filter(entity::agent_inbox_media::Column::InboxId.is_in(inbox_ids.clone()))
                    .order_by_asc(entity::agent_inbox_media::Column::InboxId)
                    .order_by_asc(entity::agent_inbox_media::Column::Position)
                    .all(transaction)
                    .await?;
                let mut media_by_inbox: HashMap<i64, Vec<entity::agent_inbox_media::Model>> =
                    HashMap::new();
                for media in media_models {
                    media_by_inbox
                        .entry(media.inbox_id)
                        .or_default()
                        .push(media);
                }

                let mut moved = Vec::with_capacity(inbox_messages.len());
                for inbox in inbox_messages {
                    let media = media_by_inbox.remove(&inbox.id).unwrap_or_default();
                    let message = entity::agent_message::ActiveModel {
                        id: NotSet,
                        agent_id: Set(inbox.agent_id.clone()),
                        message_type: Set(inbox.message_type.clone()),
                        text: Set(inbox.text.clone()),
                        tool_call_id: Set(None),
                        tool_name: Set(None),
                        tool_arguments: Set(None),
                        async_tool_execution_id: Set(inbox.async_tool_execution_id.clone()),
                        created_at: Set(inbox.created_at),
                    }
                    .insert(transaction)
                    .await?;

                    for media in &media {
                        entity::agent_message_media::ActiveModel {
                            id: Set(media.id.clone()),
                            message_id: Set(message.id),
                            position: Set(media.position),
                            mime: Set(media.mime.clone()),
                            blob: Set(media.blob.clone()),
                            preview_blob: Set(media.preview_blob.clone()),
                        }
                        .insert(transaction)
                        .await?;
                    }
                    let message_id = message.id;
                    let message_vo = message_to_vo(
                        message,
                        media
                            .into_iter()
                            .map(|media| entity::agent_message_media::Model {
                                id: media.id,
                                message_id,
                                position: media.position,
                                mime: media.mime,
                                blob: media.blob,
                                preview_blob: media.preview_blob,
                            })
                            .collect(),
                    );
                    moved.push((inbox.id, message_vo));
                }

                entity::agent_inbox_media::Entity::delete_many()
                    .filter(entity::agent_inbox_media::Column::InboxId.is_in(inbox_ids.clone()))
                    .exec(transaction)
                    .await?;
                entity::agent_inbox::Entity::delete_many()
                    .filter(entity::agent_inbox::Column::Id.is_in(inbox_ids))
                    .exec(transaction)
                    .await?;
                Ok(Some(moved))
            })
            .await,
    )?;

    let Some(moved) = moved else {
        return Ok(false);
    };
    for (inbox_id, message) in moved {
        system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::InboxRemoved { inbox_id })
            .await?;
        system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::MessageAppended { message })
            .await?;
    }
    Ok(true)
}

pub(super) fn required_field(
    value: Option<String>,
    field: &str,
    message_id: i64,
) -> Result<String, String> {
    value.ok_or_else(|| format!("message {message_id} is missing {field}"))
}
