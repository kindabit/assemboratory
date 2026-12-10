use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, TransactionError,
};
use thiserror::Error;

use crate::{
    service::{
        agent_actor::{AgentActorState, SpawnAgentActorError, spawn_agent_actor},
        agent_event_hub::{AgentEvent, InboxMediaVO, InboxVO, PublishError},
        persistence::entity,
        provider_store::ValidateInputModalityError,
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest},
    types::{AbstractMedia, AbstractMessageType, AbstractUserMessage},
};

/// 单个视频媒体文件的大小上限，按 1024 进制计算
pub const MAX_VIDEO_MEDIA_SIZE: u64 = 100 * 1024 * 1024;
/// 单个非视频媒体文件的大小上限，按 1024 进制计算
pub const MAX_OTHER_MEDIA_SIZE: u64 = 10 * 1024 * 1024;
const MAX_TOTAL_MEDIA_SIZE: u64 = 250 * 1024 * 1024;
const MAX_PREVIEW_SIZE: u64 = 512 * 1024;

struct IncomingMessage {
    text: String,
    media_list: Vec<AbstractMedia>,
    previews: Vec<Option<Vec<u8>>>,
    async_tool_execution_id: Option<String>,
    cut_in: bool,
}

fn validate_media_size(index: usize, size: u64, is_video: bool) -> Result<(), MessageAgentError> {
    let limit = if is_video {
        MAX_VIDEO_MEDIA_SIZE
    } else {
        MAX_OTHER_MEDIA_SIZE
    };
    if size > limit {
        return Err(MessageAgentError::MediaTooLarge { index, size, limit });
    }
    Ok(())
}

fn validate_total_media_size(size: u64) -> Result<(), MessageAgentError> {
    if size > MAX_TOTAL_MEDIA_SIZE {
        return Err(MessageAgentError::TotalMediaTooLarge {
            size,
            limit: MAX_TOTAL_MEDIA_SIZE,
        });
    }
    Ok(())
}

fn validate_preview_size(index: usize, size: u64) -> Result<(), MessageAgentError> {
    if size > MAX_PREVIEW_SIZE {
        return Err(MessageAgentError::PreviewTooLarge {
            index,
            size,
            limit: MAX_PREVIEW_SIZE,
        });
    }
    Ok(())
}

fn is_webp_preview(preview: &[u8]) -> bool {
    preview.len() >= 12 && &preview[..4] == b"RIFF" && &preview[8..12] == b"WEBP"
}

fn validate_message(
    text: &str,
    media_list: &[AbstractMedia],
    previews: &[Option<Vec<u8>>],
) -> Result<(), MessageAgentError> {
    if text.is_empty() {
        return Err(MessageAgentError::EmptyText);
    }
    if previews.len() != media_list.len() {
        return Err(MessageAgentError::PreviewCountMismatch {
            expected: media_list.len(),
            actual: previews.len(),
        });
    }

    let mut total_media_size = 0_u64;
    for (index, media) in media_list.iter().enumerate() {
        let parsed_mime =
            media
                .mime
                .parse::<mime::Mime>()
                .map_err(|_| MessageAgentError::InvalidMediaMime {
                    index,
                    mime: media.mime.clone(),
                })?;
        if media.blob.is_empty() {
            return Err(MessageAgentError::EmptyMedia { index });
        }

        let media_size = media.blob.len() as u64;
        validate_media_size(index, media_size, parsed_mime.type_() == mime::VIDEO)?;
        total_media_size = total_media_size.saturating_add(media_size);
        validate_total_media_size(total_media_size)?;
    }

    for (index, preview) in previews.iter().enumerate() {
        if let Some(preview) = preview {
            validate_preview_size(index, preview.len() as u64)?;
            if !is_webp_preview(preview) {
                return Err(MessageAgentError::InvalidPreview { index });
            }
        }
    }
    Ok(())
}

impl System {
    /// 发送用户消息，默认 cut_in 为 false ，其中 cut_in 可以通过 user_message_cut_in 修改
    pub async fn message_agent(
        &self,
        agent_id: &str,
        user_message: AbstractUserMessage,
        previews: Vec<Option<Vec<u8>>>,
    ) -> Result<(), MessageAgentError> {
        let AbstractUserMessage { text, media_list } = user_message;
        if text.is_empty() {
            return Err(MessageAgentError::EmptyText);
        }
        self.message_agent_internal(
            agent_id,
            IncomingMessage {
                text: crate::service::prompt::fill_user_real(&text),
                media_list,
                previews,
                async_tool_execution_id: None,
                cut_in: false,
            },
        )
        .await
        .map(|_| ())
    }

    /// 从父 Agent 向直接子 Agent 投递提示词，并以来源标记包装正文。
    /// 如果子 Agent 已在线，提示词只进入 inbox，不改变 Pause/Stop 等用户控制状态；
    /// 如果子 Agent 离线，则正常启动 Actor。返回本次提示词的 inbox ID，供调用者界定事件轮次。
    pub async fn message_child_agent(
        &self,
        parent_agent_id: &str,
        child_agent_id: &str,
        prompt: &str,
    ) -> Result<i64, MessageChildAgentError> {
        if prompt.trim().is_empty() {
            return Err(MessageChildAgentError::EmptyPrompt);
        }
        let neighbourhood = self.list_closed_neighbourhood(parent_agent_id).await?;
        if neighbourhood.agent.archived {
            return Err(MessageChildAgentError::ParentAgentArchived {
                agent_id: parent_agent_id.to_owned(),
            });
        }
        if !neighbourhood
            .children
            .iter()
            .any(|child| child.id == child_agent_id)
        {
            return Err(MessageChildAgentError::NotDirectChild {
                parent_agent_id: parent_agent_id.to_owned(),
                child_agent_id: child_agent_id.to_owned(),
            });
        }
        let inbox_id = self
            .message_agent_internal(
                child_agent_id,
                IncomingMessage {
                    text: crate::service::prompt::fill_user_agent(
                        "上级",
                        &neighbourhood.agent.name,
                        prompt,
                    ),
                    media_list: Vec::new(),
                    previews: Vec::new(),
                    async_tool_execution_id: None,
                    cut_in: false,
                },
            )
            .await?;
        Ok(inbox_id)
    }

    /// 发送异步工具执行结果，以 User 消息的形式发送并插队，支持文本、媒体和预览。
    pub async fn deliver_async_tool_result(
        &self,
        agent_id: &str,
        user_message: AbstractUserMessage,
        previews: Vec<Option<Vec<u8>>>,
        async_tool_execution_id: String,
    ) -> Result<(), MessageAgentError> {
        let AbstractUserMessage { text, media_list } = user_message;
        self.message_agent_internal(
            agent_id,
            IncomingMessage {
                text,
                media_list,
                previews,
                async_tool_execution_id: Some(async_tool_execution_id),
                cut_in: true,
            },
        )
        .await
        .map(|_| ())
    }

    /// 向指定 Agent 的 inbox 写入 User 消息，兼顾异步工具调用结果的投递。
    ///
    /// 首先校验消息文本不为空、媒体 MIME 合法并且不能有空媒体文件。
    /// 单个媒体文件，若是视频不得超过 100MB ，其它类型的媒体文件单个不得超过 10MB ，所有媒体文件大小之和不得超过 250MB 。
    /// 预览图若存在，必须为具有 RIFF/WebP 文件头的 WebP 图片，且单张不得超过 512KB 。
    /// 上述大小均按 1024 进制计算。
    /// 随后若指定 Agent 存在且不处于归档状态，则写入 inbox。
    /// 然后，若该 Agent 的 Actor 离线，则尝试启动该 Agent 的 Actor ，同一时刻一个 Agent 只能有一个在线的 Actor 。
    ///
    /// `previews` 必须与 `media_list` 等长并按位置对应，`None` 表示对应媒体没有预览。
    async fn message_agent_internal(
        &self,
        agent_id: &str,
        message: IncomingMessage,
    ) -> Result<i64, MessageAgentError> {
        let IncomingMessage {
            text,
            media_list,
            previews,
            async_tool_execution_id,
            cut_in,
        } = message;
        validate_message(&text, &media_list, &previews)?;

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
                for media in &media_list {
                    self.provider_store.validate_input_modality(
                        &agent.provider_id,
                        &agent.model_id,
                        &media.mime,
                    )?;
                }
                if let Some(async_id) = &async_tool_execution_id {
                    let execution = entity::async_tool_execution::Entity::find_by_id(async_id)
                        .filter(
                            entity::async_tool_execution::Column::AgentId
                                .eq(agent_id_for_transaction.as_str()),
                        )
                        .one(transaction)
                        .await?;
                    if execution.is_none() {
                        return Err(MessageAgentError::AsyncToolExecutionNotFound {
                            async_tool_execution_id: async_id.clone(),
                        });
                    }
                    let delivered = entity::agent_message::Entity::find()
                        .filter(entity::agent_message::Column::AsyncToolExecutionId.eq(async_id))
                        .one(transaction)
                        .await?;
                    if delivered.is_some() {
                        return Err(MessageAgentError::AsyncToolResultAlreadyDelivered {
                            async_tool_execution_id: async_id.clone(),
                        });
                    }
                }

                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set(agent_id_for_transaction.clone()),
                    cut_in: Set(cut_in),
                    message_type: Set(AbstractMessageType::User.to_string()),
                    text: Set(Some(text)),
                    async_tool_execution_id: Set(async_tool_execution_id),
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

                // 通过条件更新抢占 Actor 启动权，避免并发调用重复启动 Actor。
                let claim = entity::agent::Entity::update_many()
                    .set(entity::agent::ActiveModel {
                        actor_running: Set(true),
                        actor_state: Set(AgentActorState::Running.to_string()),
                        error: Set(None),
                        ..Default::default()
                    })
                    .filter(entity::agent::Column::Id.eq(agent.id.as_str()))
                    .filter(entity::agent::Column::Archived.eq(false))
                    .filter(entity::agent::Column::ActorRunning.eq(false))
                    .filter(
                        entity::agent::Column::ActorState.eq(AgentActorState::NoActor.to_string()),
                    )
                    .exec(transaction)
                    .await?;
                let agent = if claim.rows_affected == 1 {
                    Some(
                        entity::agent::Entity::find_by_id(agent.id)
                            .one(transaction)
                            .await?
                            .ok_or_else(|| MessageAgentError::AgentNotFound {
                                agent_id: agent_id_for_transaction.clone(),
                            })?,
                    )
                } else {
                    None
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

        // 异步结果的 NewInbox 与 Finished 必须处于同一个 AgentEventHub 临界区，
        // 防止 delete_agent 在结果落库后、Finished 发布前移除事件 topic。
        let inbox_id = inbox.id;
        let async_tool_execution_id = inbox.async_tool_execution_id.clone();
        let publish_result = async {
            self.agent_event_hub
                .publish(
                    &agent_id,
                    AgentEvent::NewInbox {
                        inbox: InboxVO {
                            id: inbox.id,
                            agent_id: inbox.agent_id,
                            cut_in: inbox.cut_in,
                            message_type: AbstractMessageType::User,
                            text: inbox.text,
                            async_tool_execution_id: inbox.async_tool_execution_id,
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
                .await?;
            if let Some(async_tool_execution_id) = async_tool_execution_id {
                self.agent_event_hub
                    .publish(
                        &agent_id,
                        AgentEvent::AsyncToolExecFinished {
                            async_tool_execution_id,
                        },
                    )
                    .await?;
            }
            Ok::<(), PublishError>(())
        }
        .await;

        if let Some(agent) = agent {
            spawn_agent_actor(self.clone(), agent_id)?;
            self.server_event_hub.publish(ServerEvent::AgentUpdate {
                agent: agent.into(),
            });
        }

        // 即使发布 inbox 事件失败，也已经完成必要的 Actor 启动，避免 actor_running 被永久占用。
        publish_result?;
        Ok(inbox_id)
    }

    /// 将仍在 inbox 中的用户消息标记为插队；重复调用是幂等的。
    ///
    /// 该操作不会唤醒 Paused/Stopped Actor，也不会把已经搬入历史的消息重新取出。
    pub async fn user_message_cut_in(&self, inbox_id: i64) -> Result<(), UserMessageCutInError> {
        self.persistence
            .transaction(async |transaction| {
                let inbox = entity::agent_inbox::Entity::find_by_id(inbox_id)
                    .one(transaction)
                    .await?
                    .ok_or(UserMessageCutInError::InboxNotFound { inbox_id })?;
                if inbox.message_type != AbstractMessageType::User.to_string() {
                    return Err(UserMessageCutInError::NotUserMessage { inbox_id });
                }
                entity::agent_inbox::ActiveModel {
                    id: Set(inbox.id),
                    cut_in: Set(true),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                Ok(())
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    UserMessageCutInError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }
}

#[derive(Error, Debug)]
pub enum MessageChildAgentError {
    #[error("child agent prompt must not be empty")]
    EmptyPrompt,
    #[error("parent agent {agent_id} is archived")]
    ParentAgentArchived { agent_id: String },
    #[error("agent {child_agent_id} is not a direct child of agent {parent_agent_id}")]
    NotDirectChild {
        parent_agent_id: String,
        child_agent_id: String,
    },
    #[error(transparent)]
    ListClosedNeighbourhood(#[from] crate::system::agent::ListClosedNeighbourhoodError),
    #[error(transparent)]
    MessageAgent(#[from] MessageAgentError),
}

#[derive(Error, Debug)]
pub enum MessageAgentError {
    #[error("message text must not be empty")]
    EmptyText,
    #[error("media at index {index} has invalid MIME type {mime:?}")]
    InvalidMediaMime { index: usize, mime: String },
    #[error("media at index {index} is empty")]
    EmptyMedia { index: usize },
    #[error("media at index {index} has size {size}, exceeding limit {limit}")]
    MediaTooLarge { index: usize, size: u64, limit: u64 },
    #[error("total media size {size} exceeds limit {limit}")]
    TotalMediaTooLarge { size: u64, limit: u64 },
    #[error("preview at index {index} has size {size}, exceeding limit {limit}")]
    PreviewTooLarge { index: usize, size: u64, limit: u64 },
    #[error("preview at index {index} does not have a WebP file header")]
    InvalidPreview { index: usize },
    #[error("preview count {actual} does not match media count {expected}")]
    PreviewCountMismatch { expected: usize, actual: usize },
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error("async tool execution {async_tool_execution_id} does not exist for this agent")]
    AsyncToolExecutionNotFound { async_tool_execution_id: String },
    #[error("async tool execution {async_tool_execution_id} already has a delivered result")]
    AsyncToolResultAlreadyDelivered { async_tool_execution_id: String },
    #[error(transparent)]
    InvalidInputModality(#[from] ValidateInputModalityError),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToPublishAgentEvent(#[from] PublishError),
    #[error(transparent)]
    FailToSpawnAgentActor(#[from] SpawnAgentActorError),
}

#[derive(Error, Debug)]
pub enum UserMessageCutInError {
    #[error("inbox message {inbox_id} does not exist")]
    InboxNotFound { inbox_id: i64 },
    #[error("inbox message {inbox_id} is not a user message")]
    NotUserMessage { inbox_id: i64 },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use sea_orm::{
        ActiveModelTrait,
        ActiveValue::{NotSet, Set},
        EntityTrait, QueryOrder,
    };

    use super::{
        MAX_OTHER_MEDIA_SIZE, MAX_PREVIEW_SIZE, MAX_TOTAL_MEDIA_SIZE, MAX_VIDEO_MEDIA_SIZE,
        MessageAgentError, UserMessageCutInError, is_webp_preview, validate_media_size,
        validate_preview_size, validate_total_media_size,
    };
    use crate::{
        service::{
            agent_actor::AgentActorState,
            agent_event_hub::AgentEvent,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
        types::{AbstractMedia, AbstractMessageType, AbstractUserMessage},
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
                    parent_id: Set(None),
                    name: Set("test agent".to_owned()),
                    session_id: Set("test-session".to_owned()),
                    provider_id: Set("commandcode".to_owned()),
                    model_id: Set("deepseek/deepseek-v4.1-flash".to_owned()),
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

    async fn insert_test_preset(system: &System) {
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_preset::ActiveModel {
                    name: Set("test preset".to_owned()),
                    description: Set(String::new()),
                    provider_id: Set("commandcode".to_owned()),
                    model_id: Set("deepseek/deepseek-v4.1-flash".to_owned()),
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
                    key_ref: Set("unused".to_owned()),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
    }

    fn webp_preview() -> Vec<u8> {
        b"RIFF\x04\x00\x00\x00WEBP".to_vec()
    }

    async fn stored_counts(system: &System) -> (usize, usize) {
        system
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
            .unwrap()
    }

    #[tokio::test]
    async fn child_command_queues_prompt_without_overriding_user_pause() {
        let system = System::new("sqlite::memory:").await.unwrap();
        insert_test_preset(&system).await;
        let cwd = std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let parent = system
            .create_agent("parent", "test preset", &cwd)
            .await
            .unwrap();
        let child = system
            .create_child_agent(&parent.id, "child", "test preset")
            .await
            .unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(child.id.clone()),
                    actor_running: Set(true),
                    actor_state: Set(AgentActorState::Paused.to_string()),
                    ..Default::default()
                }
                .update(transaction)
                .await
            })
            .await
            .unwrap();

        let inbox_id = system
            .message_child_agent(&parent.id, &child.id, "new work")
            .await
            .unwrap();
        let (inbox, stored_child) = system
            .persistence()
            .transaction(async |transaction| {
                let inbox = entity::agent_inbox::Entity::find_by_id(inbox_id)
                    .one(transaction)
                    .await?
                    .unwrap();
                let child = entity::agent::Entity::find_by_id(child.id.clone())
                    .one(transaction)
                    .await?
                    .unwrap();
                Ok::<_, sea_orm::DbErr>((inbox, child))
            })
            .await
            .unwrap();
        assert_eq!(
            inbox.text.as_deref(),
            Some("（智能体：上级/parent）\nnew work")
        );
        assert!(stored_child.actor_running);
        assert_eq!(
            stored_child.actor_state,
            AgentActorState::Paused.to_string()
        );
        let queue = system.agent_command_hub().queue(&child.id).await.unwrap();
        assert!(queue.try_recv().await.is_empty());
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
                vec![Some(webp_preview()), None],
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
        assert_eq!(media[0].preview_blob, Some(webp_preview()));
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
        assert!(inbox.message_type == AbstractMessageType::User);
        assert!(!inbox.cut_in);
    }

    #[tokio::test]
    async fn user_message_cut_in_is_opt_in_idempotent_and_type_checked() {
        let (_directory, system) = system_with_running_agent().await;
        system
            .message_agent(
                "agent",
                AbstractUserMessage {
                    text: "queued".to_owned(),
                    media_list: Vec::new(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        let inbox = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::Entity::find().one(transaction).await
            })
            .await
            .unwrap()
            .unwrap();
        assert!(!inbox.cut_in);

        system.user_message_cut_in(inbox.id).await.unwrap();
        system.user_message_cut_in(inbox.id).await.unwrap();
        let inbox = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::Entity::find_by_id(inbox.id)
                    .one(transaction)
                    .await
            })
            .await
            .unwrap()
            .unwrap();
        assert!(inbox.cut_in);

        let system_inbox = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    cut_in: Set(false),
                    message_type: Set(AbstractMessageType::System.to_string()),
                    text: Set(Some("passive".to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(1),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
        assert!(matches!(
            system.user_message_cut_in(system_inbox.id).await,
            Err(UserMessageCutInError::NotUserMessage { inbox_id })
                if inbox_id == system_inbox.id
        ));
        assert!(matches!(
            system.user_message_cut_in(i64::MAX).await,
            Err(UserMessageCutInError::InboxNotFound { inbox_id }) if inbox_id == i64::MAX
        ));
    }

    #[tokio::test]
    async fn async_tool_result_is_a_cut_in_user_with_media() {
        let (_directory, system) = system_with_running_agent().await;
        let mut events = system.agent_event_hub().subscribe("agent").await.unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                let call = entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    message_type: Set(AbstractMessageType::ToolCall.to_string()),
                    text: Set(None),
                    tool_call_id: Set(Some("call".to_owned())),
                    tool_name: Set(Some("tool".to_owned())),
                    tool_arguments: Set(Some("{}".to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::tool_execution::ActiveModel {
                    id: Set("tool-execution".to_owned()),
                    message_id: Set(call.id),
                    agent_id: Set("agent".to_owned()),
                    started_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::async_tool_execution::ActiveModel {
                    id: Set("async-execution".to_owned()),
                    tool_execution_id: Set("tool-execution".to_owned()),
                    agent_id: Set("agent".to_owned()),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();

        system
            .deliver_async_tool_result(
                "agent",
                AbstractUserMessage {
                    text: "finished".to_owned(),
                    media_list: vec![AbstractMedia {
                        mime: "image/png".to_owned(),
                        blob: vec![1, 2, 3],
                    }],
                },
                vec![Some(webp_preview())],
                "async-execution".to_owned(),
            )
            .await
            .unwrap();

        let (inbox, media) = system
            .persistence()
            .transaction(async |transaction| {
                let inbox = entity::agent_inbox::Entity::find()
                    .one(transaction)
                    .await?
                    .unwrap();
                let media = entity::agent_inbox_media::Entity::find()
                    .all(transaction)
                    .await?;
                Ok::<_, sea_orm::DbErr>((inbox, media))
            })
            .await
            .unwrap();
        assert_eq!(inbox.message_type, AbstractMessageType::User.to_string());
        assert!(inbox.cut_in);
        assert_eq!(media.len(), 1);
        assert_eq!(media[0].blob, vec![1, 2, 3]);
        assert_eq!(media[0].preview_blob, Some(webp_preview()));

        let AgentEvent::NewInbox { inbox } = events.try_recv().unwrap() else {
            panic!("expected a new inbox event");
        };
        assert!(inbox.message_type == AbstractMessageType::User);
        assert!(inbox.cut_in);
        assert_eq!(inbox.medias.len(), 1);
        assert!(inbox.medias[0].has_preview);
        assert!(matches!(
            events.try_recv().unwrap(),
            AgentEvent::AsyncToolExecFinished { async_tool_execution_id }
                if async_tool_execution_id == "async-execution"
        ));
    }

    #[tokio::test]
    async fn rejects_unsupported_media_modality_without_writing() {
        let (_directory, system) = system_with_running_agent().await;

        for mime in ["video/mp4", "text/plain", "application/octet-stream"] {
            let result = system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: "unsupported media".to_owned(),
                        media_list: vec![AbstractMedia {
                            mime: mime.to_owned(),
                            blob: vec![1],
                        }],
                    },
                    vec![None],
                )
                .await;
            assert!(matches!(
                result,
                Err(MessageAgentError::InvalidInputModality(_))
            ));
        }
        assert_eq!(stored_counts(&system).await, (0, 0));
    }

    #[tokio::test]
    async fn does_not_claim_an_offline_agent_with_residual_actor_state() {
        let (_directory, system) = system_with_running_agent().await;
        system
            .agent_command_hub()
            .create_queue("agent")
            .await
            .unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("agent".to_owned()),
                    actor_running: Set(false),
                    actor_state: Set(AgentActorState::Paused.to_string()),
                    error: Set(Some("residual error".to_owned())),
                    ..Default::default()
                }
                .update(transaction)
                .await
            })
            .await
            .unwrap();
        let mut server_events = system.server_event_hub().subscribe();

        system
            .message_agent(
                "agent",
                AbstractUserMessage {
                    text: "message".to_owned(),
                    media_list: Vec::new(),
                },
                Vec::new(),
            )
            .await
            .unwrap();

        let agent = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::Entity::find_by_id("agent")
                    .one(transaction)
                    .await
            })
            .await
            .unwrap()
            .unwrap();
        assert!(!agent.actor_running);
        assert_eq!(agent.actor_state, AgentActorState::Paused.to_string());
        assert_eq!(agent.error.as_deref(), Some("residual error"));
        assert_eq!(stored_counts(&system).await, (1, 0));
        assert!(server_events.try_recv().is_err());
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

        assert_eq!(stored_counts(&system).await, (0, 0));
    }

    #[tokio::test]
    async fn rejects_invalid_message_content_without_writing() {
        let (_directory, system) = system_with_running_agent().await;

        assert!(matches!(
            system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: String::new(),
                        media_list: Vec::new(),
                    },
                    Vec::new(),
                )
                .await,
            Err(MessageAgentError::EmptyText)
        ));
        assert!(matches!(
            system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: "media".to_owned(),
                        media_list: vec![AbstractMedia {
                            mime: "not a MIME".to_owned(),
                            blob: vec![1],
                        }],
                    },
                    vec![None],
                )
                .await,
            Err(MessageAgentError::InvalidMediaMime { index: 0, .. })
        ));
        assert!(matches!(
            system
                .message_agent(
                    "agent",
                    AbstractUserMessage {
                        text: "media".to_owned(),
                        media_list: vec![AbstractMedia {
                            mime: "image/png".to_owned(),
                            blob: Vec::new(),
                        }],
                    },
                    vec![None],
                )
                .await,
            Err(MessageAgentError::EmptyMedia { index: 0 })
        ));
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
                    vec![Some(b"RIFF\x04\x00\x00\x00JPEG".to_vec())],
                )
                .await,
            Err(MessageAgentError::InvalidPreview { index: 0 })
        ));

        assert_eq!(stored_counts(&system).await, (0, 0));
    }

    #[test]
    fn enforces_media_and_preview_size_boundaries() {
        assert!(validate_media_size(0, MAX_VIDEO_MEDIA_SIZE, true).is_ok());
        assert!(matches!(
            validate_media_size(2, MAX_VIDEO_MEDIA_SIZE + 1, true),
            Err(MessageAgentError::MediaTooLarge {
                index: 2,
                size,
                limit: MAX_VIDEO_MEDIA_SIZE,
            }) if size == MAX_VIDEO_MEDIA_SIZE + 1
        ));
        assert!(validate_media_size(0, MAX_OTHER_MEDIA_SIZE, false).is_ok());
        assert!(matches!(
            validate_media_size(1, MAX_OTHER_MEDIA_SIZE + 1, false),
            Err(MessageAgentError::MediaTooLarge {
                index: 1,
                limit: MAX_OTHER_MEDIA_SIZE,
                ..
            })
        ));
        assert!(validate_total_media_size(MAX_TOTAL_MEDIA_SIZE).is_ok());
        assert!(matches!(
            validate_total_media_size(MAX_TOTAL_MEDIA_SIZE + 1),
            Err(MessageAgentError::TotalMediaTooLarge {
                size,
                limit: MAX_TOTAL_MEDIA_SIZE,
            }) if size == MAX_TOTAL_MEDIA_SIZE + 1
        ));
        assert!(validate_preview_size(0, MAX_PREVIEW_SIZE).is_ok());
        assert!(matches!(
            validate_preview_size(3, MAX_PREVIEW_SIZE + 1),
            Err(MessageAgentError::PreviewTooLarge {
                index: 3,
                size,
                limit: MAX_PREVIEW_SIZE,
            }) if size == MAX_PREVIEW_SIZE + 1
        ));
    }

    #[test]
    fn validates_webp_preview_file_headers() {
        assert!(is_webp_preview(&webp_preview()));
        assert!(!is_webp_preview(b"RIFF"));
        assert!(!is_webp_preview(b"RIFF\x04\x00\x00\x00JPEG"));
    }
}
