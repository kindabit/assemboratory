//! Agent 的生命周期
//!
//! 创建后： actor_running=false & actor_state=NoActor & archived=false
//! 运行中： actor_running=true & actor_state!=NoActor & archived=false
//! 归档后： actor_running=false & actor_state=NoActor & archived=true

use std::path::{Path, PathBuf};

use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, TransactionError,
    sea_query::Query,
};
use serde::Deserialize;
use sha2::Digest;
use thiserror::Error;

use crate::{
    service::{
        agent_actor::{AgentActorState, SpawnAgentActorError, spawn_agent_actor},
        agent_command_hub::CreateQueueError,
        agent_event_hub::CreateTopicError,
        persistence::{derived::AgentSanitized, entity},
        prompt::SystemPromptAgentPreset,
        provider_store::{
            ValidateQuadError,
            types::{Format, Preset},
        },
        secret_store,
        server_event_hub::ServerEvent,
    },
    system::{System, SystemLockRequest},
    types::{AbstractMessageType, ClosedNeighbourhood, NetworkParameter, neighbourhood_models},
};

async fn has_active_async_tool(
    transaction: &DatabaseTransaction,
    agent_id: &str,
) -> Result<bool, sea_orm::DbErr> {
    // 一次主查询找出没有任何最终结果引用的异步执行。
    // NOT IN 子查询必须排除 NULL，否则 SQL 的三值逻辑会让整个条件始终不为 TRUE。
    let message_results = Query::select()
        .column(entity::agent_message::Column::AsyncToolExecutionId)
        .from(entity::agent_message::Entity)
        .and_where(entity::agent_message::Column::AgentId.eq(agent_id))
        .and_where(entity::agent_message::Column::AsyncToolExecutionId.is_not_null())
        .to_owned();
    let inbox_results = Query::select()
        .column(entity::agent_inbox::Column::AsyncToolExecutionId)
        .from(entity::agent_inbox::Entity)
        .and_where(entity::agent_inbox::Column::AgentId.eq(agent_id))
        .and_where(entity::agent_inbox::Column::AsyncToolExecutionId.is_not_null())
        .to_owned();
    let active = entity::async_tool_execution::Entity::find()
        .filter(entity::async_tool_execution::Column::AgentId.eq(agent_id))
        .filter(entity::async_tool_execution::Column::Id.not_in_subquery(message_results))
        .filter(entity::async_tool_execution::Column::Id.not_in_subquery(inbox_results))
        .one(transaction)
        .await?;
    Ok(active.is_some())
}

async fn validate_new_cwd(cwd: &str) -> Result<String, CreateAgentError> {
    if cwd.trim().is_empty() {
        return Err(CreateAgentError::EmptyWorkingDirectory);
    }
    if cwd.chars().any(char::is_control) {
        return Err(
            CreateAgentError::WorkingDirectoryContainsControlCharacters {
                cwd: cwd.to_owned(),
            },
        );
    }
    let path = Path::new(cwd);
    if !path.is_absolute() {
        return Err(CreateAgentError::WorkingDirectoryNotAbsolute {
            cwd: cwd.to_owned(),
        });
    }
    let metadata = tokio::fs::metadata(path).await.map_err(|source| {
        CreateAgentError::FailToInspectWorkingDirectory {
            cwd: cwd.to_owned(),
            source,
        }
    })?;
    if !metadata.is_dir() {
        return Err(CreateAgentError::WorkingDirectoryNotDirectory {
            cwd: cwd.to_owned(),
        });
    }
    Ok(cwd.to_owned())
}

#[derive(Deserialize)]
pub struct ConfigAgentParameter {
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    /// 为 None 表示不更新 key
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
    /// 自动批准所有审批；需要真实用户输入的交互会直接失败。
    pub auto_mode: bool,
}

pub struct AgentToolPolicy {
    pub auto_mode: bool,
    pub cwd: PathBuf,
}

impl System {
    /// 使用指定 Agent Preset 和工作目录创建根 Agent 并设置系统提示词。
    ///
    /// agent_name 和 agent_preset_name 会先 trim ，且不能为空。
    /// agent_name 在闭邻域内不能重复。cwd 必须是已存在目录的绝对路径，创建后不可修改。
    pub async fn create_agent(
        &self,
        agent_name: &str,
        agent_preset_name: &str,
        cwd: &str,
    ) -> Result<AgentSanitized, CreateAgentError> {
        self.create_agent_with_parent(None, agent_name, agent_preset_name, Some(cwd))
            .await
    }

    /// 使用指定 Agent Preset 创建直接子 Agent，并在创建事务内校验闭邻域名称唯一性。
    pub async fn create_child_agent(
        &self,
        parent_agent_id: &str,
        agent_name: &str,
        agent_preset_name: &str,
    ) -> Result<AgentSanitized, CreateAgentError> {
        self.create_agent_with_parent(Some(parent_agent_id), agent_name, agent_preset_name, None)
            .await
    }

    async fn create_agent_with_parent(
        &self,
        parent_agent_id: Option<&str>,
        agent_name: &str,
        agent_preset_name: &str,
        requested_cwd: Option<&str>,
    ) -> Result<AgentSanitized, CreateAgentError> {
        let agent_name = agent_name.trim();
        if agent_name.is_empty() {
            return Err(CreateAgentError::EmptyAgentName);
        }
        if agent_name.contains(['\r', '\n']) {
            return Err(CreateAgentError::MultilineAgentName);
        }
        let agent_preset_name = agent_preset_name.trim();
        if agent_preset_name.is_empty() {
            return Err(CreateAgentError::EmptyAgentPresetName);
        }
        let requested_cwd = match requested_cwd {
            Some(cwd) => Some(validate_new_cwd(cwd).await?),
            None => None,
        };
        debug_assert_eq!(parent_agent_id.is_none(), requested_cwd.is_some());

        // ServerEventHub 同时串行化根 Agent 与子 Agent 的创建，避免并发创建绕过重名校验。
        // 子 Agent 创建还锁定父 Agent，防止父 Agent 在创建过程中被删除。
        let mut lock_requests = vec![
            SystemLockRequest::SecretStoreTransaction,
            SystemLockRequest::ServerEventHub,
        ];
        if let Some(parent_agent_id) = parent_agent_id {
            lock_requests.push(SystemLockRequest::AgentTransaction {
                agent_id: parent_agent_id.to_owned(),
            });
        }
        let _locks = self.locks.acquire_locks(lock_requests).await;
        let parent_agent_id = parent_agent_id.map(str::to_owned);
        let agent_name = agent_name.to_owned();
        let agent_preset_name = agent_preset_name.to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let session_id = uuid::Uuid::new_v4().to_string();
        let created_at = chrono::Utc::now().timestamp_millis();
        let provider_store = self.provider_store.clone();
        let initial_tools = serde_json::to_value(self.tool_store.tool_specs())
            .expect("tool specs must be serializable");

        let model = self
            .persistence
            .transaction(async |transaction| {
                let agents = entity::agent::Entity::find().all(transaction).await?;
                let (cwd, auto_mode) = if let Some(parent_agent_id) = &parent_agent_id {
                    let parent = agents
                        .iter()
                        .find(|agent| &agent.id == parent_agent_id)
                        .ok_or_else(|| CreateAgentError::ParentAgentNotFound {
                            agent_id: parent_agent_id.clone(),
                        })?;
                    if parent.archived {
                        return Err(CreateAgentError::ParentAgentArchived {
                            agent_id: parent_agent_id.clone(),
                        });
                    }
                    let neighbourhood = neighbourhood_models(&agents, parent_agent_id)
                        .expect("the parent was just loaded");
                    if neighbourhood.contains_name(&agent_name) {
                        return Err(CreateAgentError::DuplicateAgentName {
                            name: agent_name.clone(),
                        });
                    }
                    (parent.cwd.clone(), parent.auto_mode)
                } else {
                    // 新根 Agent 会进入每个根 Agent 的闭邻域，因此也不能与任何根 Agent 的
                    // 直接子级重名，否则那个根 Agent 的平级集合和下级集合会相交。
                    let root_ids: std::collections::HashSet<_> = agents
                        .iter()
                        .filter(|agent| agent.parent_id.is_none())
                        .map(|agent| agent.id.as_str())
                        .collect();
                    if agents.iter().any(|agent| {
                        agent.name == agent_name
                            && (agent.parent_id.is_none()
                                || agent
                                    .parent_id
                                    .as_deref()
                                    .is_some_and(|parent_id| root_ids.contains(parent_id)))
                    }) {
                        return Err(CreateAgentError::DuplicateAgentName {
                            name: agent_name.clone(),
                        });
                    }
                    (
                        requested_cwd
                            .clone()
                            .expect("root Agent creation must provide a working directory"),
                        false,
                    )
                };

                let preset = entity::agent_preset::Entity::find_by_id(agent_preset_name.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| CreateAgentError::AgentPresetNotFound {
                        name: agent_preset_name.clone(),
                    })?;
                let agent_presets = entity::agent_preset::Entity::find()
                    .order_by_asc(entity::agent_preset::Column::Name)
                    .all(transaction)
                    .await?;
                let system_prompt_presets = agent_presets
                    .iter()
                    .map(|preset| SystemPromptAgentPreset {
                        name: &preset.name,
                        description: &preset.description,
                    })
                    .collect::<Vec<_>>();
                // 预设由 upsert_agent_preset 校验过四元组，查不到模型说明预设创建流程有缺陷。
                let input_modalities = provider_store
                    .input_modalities(&preset.provider_id, &preset.model_id)
                    .expect("agent preset must reference a model in the provider metadata");

                let model = entity::agent::ActiveModel {
                    id: Set(id),
                    parent_id: Set(parent_agent_id),
                    name: Set(agent_name),
                    session_id: Set(session_id),
                    provider_id: Set(preset.provider_id),
                    model_id: Set(preset.model_id),
                    format: Set(preset.format),
                    preset: Set(preset.preset),
                    network_parameter: Set(preset.network_parameter),
                    network_error_retry: Set(preset.network_error_retry),
                    server_error_retry: Set(preset.server_error_retry),
                    malformed_output_retry: Set(preset.malformed_output_retry),
                    context_size: Set(0),
                    latest_tps: Set(0),
                    latest_cache_hit_rate: Set(0.0),
                    cache_heartbeat_interval: Set(preset.cache_heartbeat_interval),
                    cache_heartbeat_minimal_context: Set(preset.cache_heartbeat_minimal_context),
                    last_inference_request_time: Set(None),
                    last_cache_heartbeat_time: Set(None),
                    max_cache_heartbeat_time: Set(None),
                    initial_tools: Set(initial_tools),
                    cwd: Set(cwd),
                    auto_mode: Set(auto_mode),
                    key_ref: Set(preset.key_ref),
                    actor_running: Set(false),
                    archived: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(None),
                    created_at: Set(created_at),
                }
                .insert(transaction)
                .await
                .map_err(CreateAgentError::FailToAccessDatabase)?;

                entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set(model.id.clone()),
                    message_type: Set(AbstractMessageType::System.to_string()),
                    text: Set(Some(crate::service::prompt::fill_system_prompt(
                        &model.name,
                        input_modalities,
                        &model.cwd,
                        &system_prompt_presets,
                    ))),
                    tool_call_id: Set(None),
                    tool_name: Set(None),
                    tool_arguments: Set(None),
                    async_tool_execution_id: Set(None),
                    created_at: Set(created_at),
                }
                .insert(transaction)
                .await
                .map_err(CreateAgentError::FailToAccessDatabase)?;
                Ok(model)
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

    /// 读取 Agent 创建时确定的工作目录。该值不可通过配置接口修改。
    pub async fn get_agent_cwd(&self, agent_id: &str) -> Result<PathBuf, GetAgentCwdError> {
        let agent_id = agent_id.to_owned();
        self.persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| GetAgentCwdError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                Ok(PathBuf::from(model.cwd))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    GetAgentCwdError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }

    /// 读取工具交互所需的自动模式与工作目录快照。
    pub async fn get_agent_tool_policy(
        &self,
        agent_id: &str,
    ) -> Result<AgentToolPolicy, GetAgentToolPolicyError> {
        let agent_id = agent_id.to_owned();
        self.persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| GetAgentToolPolicyError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                Ok(AgentToolPolicy {
                    auto_mode: model.auto_mode,
                    cwd: PathBuf::from(model.cwd),
                })
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    GetAgentToolPolicyError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }

    /// 查询指定 Agent 的闭邻域：直接上级、自身、全部平级和全部直接下级。
    pub async fn list_closed_neighbourhood(
        &self,
        agent_id: &str,
    ) -> Result<ClosedNeighbourhood, ListClosedNeighbourhoodError> {
        let _locks = self
            .locks
            .acquire_locks([SystemLockRequest::AgentTransaction {
                agent_id: agent_id.to_owned(),
            }])
            .await;
        let agent_id = agent_id.to_owned();
        self.persistence
            .transaction(async |transaction| {
                let agents = entity::agent::Entity::find().all(transaction).await?;
                let neighbourhood = neighbourhood_models(&agents, &agent_id).ok_or_else(|| {
                    ListClosedNeighbourhoodError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    }
                })?;
                Ok(neighbourhood.into())
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    ListClosedNeighbourhoodError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }

    /// 归档指定 Agent
    ///
    /// 被归档 Agent 必须 actor_running=false 并且 actor_state=NoActor 同时没有未结算的异步工具调用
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
                if has_active_async_tool(transaction, agent_id.as_str()).await? {
                    return Err(ArchiveAgentError::AgentHasRunningAsyncTool {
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
    /// Agent 必须 archived=true 、 actor_running=false 并且 actor_state=NoActor 。
    /// 若 inbox 中有 User 消息且 Actor 离线，则尝试启动 Actor 。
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
        let (model, actor_claimed) = self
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

                let has_user_inbox = entity::agent_inbox::Entity::find()
                    .filter(entity::agent_inbox::Column::AgentId.eq(agent_id.as_str()))
                    .filter(
                        entity::agent_inbox::Column::MessageType
                            .eq(AbstractMessageType::User.to_string()),
                    )
                    .one(transaction)
                    .await?
                    .is_some();
                let model = entity::agent::ActiveModel {
                    id: Set(model.id),
                    archived: Set(false),
                    ..Default::default()
                }
                .update(transaction)
                .await?;

                let actor_claimed = if has_user_inbox {
                    let claim = entity::agent::Entity::update_many()
                        .set(entity::agent::ActiveModel {
                            actor_running: Set(true),
                            actor_state: Set(AgentActorState::Running.to_string()),
                            error: Set(None),
                            ..Default::default()
                        })
                        .filter(entity::agent::Column::Id.eq(model.id.as_str()))
                        .filter(entity::agent::Column::Archived.eq(false))
                        .filter(entity::agent::Column::ActorRunning.eq(false))
                        .filter(
                            entity::agent::Column::ActorState
                                .eq(AgentActorState::NoActor.to_string()),
                        )
                        .exec(transaction)
                        .await?;
                    claim.rows_affected == 1
                } else {
                    false
                };
                let model = if actor_claimed {
                    entity::agent::Entity::find_by_id(model.id)
                        .one(transaction)
                        .await?
                        .ok_or_else(|| UnarchiveAgentError::AgentNotFound {
                            agent_id: agent_id.clone(),
                        })?
                } else {
                    model
                };

                Ok((model, actor_claimed))
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    UnarchiveAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        if actor_claimed {
            spawn_agent_actor(self.clone(), agent_id)?;
        }
        self.server_event_hub.publish(ServerEvent::AgentUpdate {
            agent: model.clone().into(),
        });
        Ok(model.into())
    }

    /// 删除 Agent
    ///
    /// 被删除的 Agent 必须已归档，同时没有未结算的异步工具调用，
    /// 删除 Agent 的同时删除连带历史消息并在 key 无人使用时从操作系统 keyring 中删除该 key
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
                if has_active_async_tool(transaction, agent_id.as_str()).await? {
                    return Err(DeleteAgentError::AgentHasRunningAsyncTool {
                        agent_id: agent_id.clone(),
                    });
                }
                let has_children = entity::agent::Entity::find()
                    .filter(entity::agent::Column::ParentId.eq(agent_id.as_str()))
                    .one(transaction)
                    .await?
                    .is_some();
                if has_children {
                    return Err(DeleteAgentError::AgentHasChildren {
                        agent_id: agent_id.clone(),
                    });
                }

                entity::agent_inbox_media::Entity::delete_many()
                    .filter(
                        entity::agent_inbox_media::Column::InboxId.in_subquery(
                            Query::select()
                                .column(entity::agent_inbox::Column::Id)
                                .from(entity::agent_inbox::Entity)
                                .and_where(
                                    entity::agent_inbox::Column::AgentId.eq(agent_id.as_str()),
                                )
                                .to_owned(),
                        ),
                    )
                    .exec(transaction)
                    .await?;
                entity::agent_inbox::Entity::delete_many()
                    .filter(entity::agent_inbox::Column::AgentId.eq(agent_id.as_str()))
                    .exec(transaction)
                    .await?;

                entity::agent_message_media::Entity::delete_many()
                    .filter(
                        entity::agent_message_media::Column::MessageId.in_subquery(
                            Query::select()
                                .column(entity::agent_message::Column::Id)
                                .from(entity::agent_message::Entity)
                                .and_where(
                                    entity::agent_message::Column::AgentId.eq(agent_id.as_str()),
                                )
                                .to_owned(),
                        ),
                    )
                    .exec(transaction)
                    .await?;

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

    /// 配置 Agent
    ///
    /// 首先校验 network_parameter 中的超时值均非零；若 key 为 Some ，则还需校验 key 非空且可作为合法 HTTP Header 值。
    /// 当该 Agent 未归档且 Actor 不在线时，可以更新该 Agent 的配置。
    /// `key` 为 `None` 时保留现有 Key；更新 Key 后，不再被使用的旧 Key 会从操作系统 keyring 中删除。
    pub async fn config_agent(
        &self,
        agent_id: &str,
        parameter: ConfigAgentParameter,
    ) -> Result<AgentSanitized, ConfigAgentError> {
        if !parameter.network_parameter.validate() {
            return Err(ConfigAgentError::InvalidNetworkTimeout);
        }
        if parameter.cache_heartbeat_interval < 0 {
            return Err(ConfigAgentError::InvalidCacheHeartbeatInterval);
        }
        if parameter.cache_heartbeat_minimal_context < 0 {
            return Err(ConfigAgentError::InvalidCacheHeartbeatMinimalContext);
        }
        if let Some(key) = parameter.key.as_deref() {
            if key.is_empty() {
                return Err(ConfigAgentError::EmptyKey);
            }
            reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
                .map_err(ConfigAgentError::InvalidKey)?;
        }
        self.provider_store.validate_quad(
            &parameter.provider_id,
            &parameter.model_id,
            parameter.format,
            parameter.preset,
        )?;
        let _locks = self
            .locks
            .acquire_locks([
                SystemLockRequest::SecretStoreTransaction,
                SystemLockRequest::AgentTransaction {
                    agent_id: agent_id.to_owned(),
                },
                SystemLockRequest::ServerEventHub,
            ])
            .await;
        let ConfigAgentParameter {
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
            auto_mode,
        } = parameter;
        let agent_id = agent_id.to_owned();
        let key_ref = key.as_ref().map(|key| {
            sha2::Sha256::digest(key.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        });
        let network_parameter = serde_json::to_value(network_parameter)
            .map_err(ConfigAgentError::InvalidNetworkParameter)?;

        let (model, obsolete_key_ref) = self
            .persistence
            .transaction(async |transaction| {
                let model = entity::agent::Entity::find_by_id(agent_id.as_str())
                    .one(transaction)
                    .await?
                    .ok_or_else(|| ConfigAgentError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                if model.archived {
                    return Err(ConfigAgentError::AgentArchived {
                        agent_id: agent_id.clone(),
                    });
                }
                if model.actor_running || model.actor_state != AgentActorState::NoActor.to_string()
                {
                    return Err(ConfigAgentError::AgentRunning {
                        agent_id: agent_id.clone(),
                    });
                }

                if let (Some(key_ref), Some(key)) = (&key_ref, &key) {
                    secret_store::set(key_ref, key).await?;
                }

                let previous_key_ref = model.key_ref;
                let cache_namespace_changed = model.provider_id != provider_id
                    || model.model_id != model_id
                    || key_ref
                        .as_ref()
                        .is_some_and(|key_ref| key_ref != &previous_key_ref);
                let model = entity::agent::ActiveModel {
                    id: Set(model.id),
                    provider_id: Set(provider_id),
                    model_id: Set(model_id),
                    format: Set(format.to_string()),
                    preset: Set(preset.to_string()),
                    network_parameter: Set(network_parameter),
                    network_error_retry: Set(network_error_retry),
                    server_error_retry: Set(server_error_retry),
                    malformed_output_retry: Set(malformed_output_retry),
                    cache_heartbeat_interval: Set(cache_heartbeat_interval),
                    cache_heartbeat_minimal_context: Set(cache_heartbeat_minimal_context),
                    auto_mode: Set(auto_mode),
                    context_size: if cache_namespace_changed {
                        Set(0)
                    } else {
                        NotSet
                    },
                    latest_tps: if cache_namespace_changed {
                        Set(0)
                    } else {
                        NotSet
                    },
                    latest_cache_hit_rate: if cache_namespace_changed {
                        Set(0.0)
                    } else {
                        NotSet
                    },
                    last_inference_request_time: if cache_namespace_changed {
                        Set(None)
                    } else {
                        NotSet
                    },
                    last_cache_heartbeat_time: if cache_namespace_changed {
                        Set(None)
                    } else {
                        NotSet
                    },
                    key_ref: match &key_ref {
                        Some(key_ref) => Set(key_ref.clone()),
                        None => NotSet,
                    },
                    ..Default::default()
                }
                .update(transaction)
                .await?;

                let obsolete_key_ref = match key_ref.as_deref() {
                    Some(key_ref) if previous_key_ref != key_ref => {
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
                    ConfigAgentError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.server_event_hub.publish(ServerEvent::AgentUpdate {
            agent: model.clone().into(),
        });
        if let Some(key_ref) = obsolete_key_ref {
            secret_store::delete(&key_ref).await?;
        }
        Ok(model.into())
    }

    /// 设置缓存保活的绝对截止时间，或通过 None 关闭缓存保活
    ///
    /// 该操作不改变 Actor 状态，也不要求 Actor 离线；归档 Agent 保持只读。
    pub async fn toggle_cache_heartbeat(
        &self,
        agent_id: &str,
        max_cache_heartbeat_time: Option<i64>,
    ) -> Result<AgentSanitized, ToggleCacheHeartbeatError> {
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
                    .ok_or_else(|| ToggleCacheHeartbeatError::AgentNotFound {
                        agent_id: agent_id.clone(),
                    })?;
                if model.archived {
                    return Err(ToggleCacheHeartbeatError::AgentArchived {
                        agent_id: agent_id.clone(),
                    });
                }

                entity::agent::ActiveModel {
                    id: Set(model.id),
                    max_cache_heartbeat_time: Set(max_cache_heartbeat_time),
                    ..Default::default()
                }
                .update(transaction)
                .await
                .map_err(ToggleCacheHeartbeatError::FailToAccessDatabase)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    ToggleCacheHeartbeatError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })?;

        self.server_event_hub.publish(ServerEvent::AgentUpdate {
            agent: model.clone().into(),
        });
        Ok(model.into())
    }
}

#[derive(Error, Debug)]
pub enum CreateAgentError {
    #[error("working directory must not be empty")]
    EmptyWorkingDirectory,
    #[error("working directory must not contain control characters: {cwd:?}")]
    WorkingDirectoryContainsControlCharacters { cwd: String },
    #[error("working directory must be an absolute path: {cwd}")]
    WorkingDirectoryNotAbsolute { cwd: String },
    #[error("failed to inspect working directory {cwd}: {source}")]
    FailToInspectWorkingDirectory {
        cwd: String,
        #[source]
        source: std::io::Error,
    },
    #[error("working directory is not a directory: {cwd}")]
    WorkingDirectoryNotDirectory { cwd: String },
    #[error("agent name must not be empty")]
    EmptyAgentName,
    #[error("agent name must not contain line breaks")]
    MultilineAgentName,
    #[error("agent preset name must not be empty")]
    EmptyAgentPresetName,
    #[error("agent name {name} already exists in the closed neighbourhood")]
    DuplicateAgentName { name: String },
    #[error("parent agent {agent_id} does not exist")]
    ParentAgentNotFound { agent_id: String },
    #[error("parent agent {agent_id} is archived")]
    ParentAgentArchived { agent_id: String },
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
pub enum GetAgentCwdError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum GetAgentToolPolicyError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum ListClosedNeighbourhoodError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum ArchiveAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error("agent {agent_id} has a running actor")]
    AgentRunning { agent_id: String },
    #[error("agent {agent_id} has a running async tool")]
    AgentHasRunningAsyncTool { agent_id: String },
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
    #[error(transparent)]
    FailToSpawnAgentActor(#[from] SpawnAgentActorError),
}

#[derive(Error, Debug)]
pub enum DeleteAgentError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is not archived")]
    AgentNotArchived { agent_id: String },
    #[error("agent {agent_id} has a running async tool")]
    AgentHasRunningAsyncTool { agent_id: String },
    #[error("agent {agent_id} still has child agents")]
    AgentHasChildren { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
    #[error(transparent)]
    FailToDeleteKey(#[from] secret_store::DeleteError),
}

#[derive(Error, Debug)]
pub enum ConfigAgentError {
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
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error("agent {agent_id} has a running actor")]
    AgentRunning { agent_id: String },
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
pub enum ToggleCacheHeartbeatError {
    #[error("agent {agent_id} does not exist")]
    AgentNotFound { agent_id: String },
    #[error("agent {agent_id} is archived")]
    AgentArchived { agent_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use std::panic::AssertUnwindSafe;

    use futures_util::FutureExt;
    use sea_orm::{
        ActiveModelTrait,
        ActiveValue::{NotSet, Set},
        EntityTrait,
    };

    use super::{
        ArchiveAgentError, ConfigAgentError, ConfigAgentParameter, CreateAgentError,
        DeleteAgentError, ToggleCacheHeartbeatError, UnarchiveAgentError,
    };
    use crate::{
        service::{
            agent_actor::AgentActorState,
            persistence::entity,
            provider_store::types::{Format, Preset},
            server_event_hub::ServerEvent,
        },
        system::System,
        types::{AbstractMessageType, NetworkParameter},
    };

    fn database_url(directory: &tempfile::TempDir) -> String {
        let path = directory
            .path()
            .join("agent.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        format!("sqlite://{path}?mode=rwc")
    }

    fn config_parameter(key: Option<&str>) -> ConfigAgentParameter {
        ConfigAgentParameter {
            provider_id: "commandcode".to_owned(),
            model_id: "deepseek/deepseek-v4.1-flash".to_owned(),
            format: Format::OpenAIChatCompletions,
            preset: Preset::High,
            key: key.map(str::to_owned),
            network_parameter: NetworkParameter {
                connection_timeout: 2000,
                streaming_first_token_timeout: 3000,
                streaming_sse_timeout: 4000,
                non_streaming_response_timeout: 5000,
            },
            network_error_retry: 1,
            server_error_retry: 2,
            malformed_output_retry: 3,
            cache_heartbeat_interval: 10,
            cache_heartbeat_minimal_context: 100,
            auto_mode: false,
        }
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
        insert_preset_with_model(
            system,
            "shared key preset",
            "commandcode",
            "deepseek/deepseek-v4.1-flash",
        )
        .await;
    }

    async fn insert_preset_with_model(
        system: &System,
        name: &str,
        provider_id: &str,
        model_id: &str,
    ) {
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_preset::ActiveModel {
                    name: Set(name.to_owned()),
                    description: Set(String::new()),
                    provider_id: Set(provider_id.to_owned()),
                    model_id: Set(model_id.to_owned()),
                    format: Set(Format::OpenAIChatCompletions.to_string()),
                    preset: Set(Preset::Off.to_string()),
                    network_parameter: Set(serde_json::json!({
                        "connection_timeout": 1000,
                        "streaming_first_token_timeout": 1000,
                        "streaming_sse_timeout": 1000,
                        "non_streaming_response_timeout": 1000
                    })),
                    network_error_retry: Set(1),
                    server_error_retry: Set(2),
                    malformed_output_retry: Set(3),
                    cache_heartbeat_interval: Set(5),
                    cache_heartbeat_minimal_context: Set(100),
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
    async fn create_agent_trims_and_validates_names() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;

        assert!(matches!(
            system
                .create_agent(
                    " \t",
                    "shared key preset",
                    directory.path().to_str().unwrap()
                )
                .await,
            Err(CreateAgentError::EmptyAgentName)
        ));
        assert!(matches!(
            system
                .create_agent("agent", " \n", directory.path().to_str().unwrap())
                .await,
            Err(CreateAgentError::EmptyAgentPresetName)
        ));

        let created = system
            .create_agent(
                "  agent  ",
                "  shared key preset  ",
                directory.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(created.name, "agent");
        assert_eq!(created.cwd, directory.path().to_string_lossy());
        assert_eq!(created.network_error_retry, 1);
        assert_eq!(created.server_error_retry, 2);
        assert_eq!(created.malformed_output_retry, 3);
        assert_eq!(created.cache_heartbeat_interval, 5);
        assert_eq!(created.cache_heartbeat_minimal_context, 100);
        assert_eq!(created.context_size, 0);
        assert_eq!(created.max_cache_heartbeat_time, None);
        let expected_tools = system.tool_store().tool_specs();
        assert_eq!(created.initial_tools, expected_tools);
        assert_eq!(created.last_inference_request_time, None);
        assert_eq!(created.last_cache_heartbeat_time, None);
        assert_eq!(
            system.get_agent_cwd(&created.id).await.unwrap(),
            directory.path()
        );
        assert_eq!(
            crate::service::tool_store::resolve_agent_path(
                &system,
                &created.id,
                Some(std::path::Path::new("nested/file.rs")),
            )
            .await
            .unwrap(),
            directory.path().join("nested/file.rs")
        );
        assert_eq!(
            crate::service::tool_store::resolve_agent_path(&system, &created.id, None)
                .await
                .unwrap(),
            directory.path()
        );
        assert_eq!(stored_agent(&system, &created.id).await.name, "agent");
    }

    #[tokio::test]
    async fn create_agent_assigns_unique_persistent_session_ids() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;
        let root = system
            .create_agent(
                "root",
                "shared key preset",
                directory.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        let child = system
            .create_child_agent(&root.id, "child", "shared key preset")
            .await
            .unwrap();

        let stored_root = stored_agent(&system, &root.id).await;
        let stored_child = stored_agent(&system, &child.id).await;
        assert!(uuid::Uuid::parse_str(&stored_root.session_id).is_ok());
        assert!(uuid::Uuid::parse_str(&stored_child.session_id).is_ok());
        assert_ne!(stored_root.session_id, stored_root.id);
        assert_ne!(stored_child.session_id, stored_child.id);
        assert_ne!(stored_root.session_id, stored_child.session_id);
        assert_eq!(
            stored_agent(&system, &root.id).await.session_id,
            stored_root.session_id
        );
    }

    #[tokio::test]
    async fn create_agent_requires_an_existing_absolute_directory() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;
        let file = directory.path().join("file.txt");
        tokio::fs::write(&file, "content").await.unwrap();

        assert!(matches!(
            system.create_agent("agent", "shared key preset", " ").await,
            Err(CreateAgentError::EmptyWorkingDirectory)
        ));
        assert!(matches!(
            system
                .create_agent("agent", "shared key preset", "relative")
                .await,
            Err(CreateAgentError::WorkingDirectoryNotAbsolute { .. })
        ));
        assert!(matches!(
            system
                .create_agent("agent", "shared key preset", "bad\npath")
                .await,
            Err(CreateAgentError::WorkingDirectoryContainsControlCharacters { .. })
        ));
        assert!(matches!(
            system
                .create_agent("agent", "shared key preset", file.to_str().unwrap())
                .await,
            Err(CreateAgentError::WorkingDirectoryNotDirectory { .. })
        ));
        assert!(matches!(
            system
                .create_agent(
                    "agent",
                    "shared key preset",
                    directory.path().join("missing").to_str().unwrap(),
                )
                .await,
            Err(CreateAgentError::FailToInspectWorkingDirectory { .. })
        ));
    }

    #[tokio::test]
    async fn child_agents_use_current_tools_and_inherit_execution_policy() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;
        let root = system
            .create_agent(
                "root",
                "shared key preset",
                directory.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set(root.id.clone()),
                    initial_tools: Set(serde_json::json!([])),
                    auto_mode: Set(true),
                    ..Default::default()
                }
                .update(transaction)
                .await
            })
            .await
            .unwrap();

        let child = system
            .create_child_agent(&root.id, "child", "shared key preset")
            .await
            .unwrap();
        let current_tools = system.tool_store().tool_specs();
        assert_eq!(child.initial_tools, current_tools);
        assert_eq!(child.cwd, root.cwd);
        assert!(!root.auto_mode);
        assert!(child.auto_mode);
    }

    #[tokio::test]
    async fn system_prompt_states_the_preset_model_input_modalities() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_preset_with_model(
            &system,
            "image preset",
            "commandcode",
            "deepseek/deepseek-v4.1-flash",
        )
        .await;
        insert_preset_with_model(
            &system,
            "text preset",
            "commandcode",
            "inclusionai/ling-3.1-flash",
        )
        .await;

        for (preset, expected, unexpected) in [
            (
                "image preset",
                "你能接受多种输入模态，除了文本以外，你还能理解图片",
                "你只能理解文本",
            ),
            ("text preset", "你只能理解文本", "你能接受多种输入模态"),
        ] {
            let agent = system
                .create_agent(preset, preset, directory.path().to_str().unwrap())
                .await
                .unwrap();
            let snapshot = system.get_agent_snapshot(&agent.id).await.unwrap();
            let text = snapshot.message[0].text.clone().unwrap();
            assert!(text.contains(directory.path().to_str().unwrap()), "{text}");
            // 「理解」与模态清单之间是否有空格由模板决定，断言时忽略空白字符。
            let normalized = text.replace(char::is_whitespace, "");
            assert!(normalized.contains(expected), "{preset}: {text}");
            assert!(!normalized.contains(unexpected), "{preset}: {text}");
            assert!(text.contains("以下是当前已有的预设"), "{text}");
            let image_position = text.find("## image preset").unwrap();
            let text_position = text.find("## text preset").unwrap();
            assert!(image_position < text_position, "{text}");
        }
    }

    #[tokio::test]
    async fn create_agent_panics_when_the_preset_model_is_missing() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_preset_with_model(&system, "unknown preset", "unused", "unused").await;

        // 预设指向元数据里不存在的模型说明预设创建流程有缺陷，必须 panic 而不是继续创建 Agent。
        let result = AssertUnwindSafe(system.create_agent(
            "agent",
            "unknown preset",
            directory.path().to_str().unwrap(),
        ))
        .catch_unwind()
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn config_agent_rejects_invalid_network_parameters_and_keys() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();

        for field in 0..4 {
            let mut parameter = config_parameter(None);
            match field {
                0 => parameter.network_parameter.connection_timeout = 0,
                1 => parameter.network_parameter.streaming_first_token_timeout = 0,
                2 => parameter.network_parameter.streaming_sse_timeout = 0,
                3 => parameter.network_parameter.non_streaming_response_timeout = 0,
                _ => unreachable!(),
            }
            assert!(matches!(
                system.config_agent("missing", parameter).await,
                Err(ConfigAgentError::InvalidNetworkTimeout)
            ));
        }
        let mut invalid_heartbeat = config_parameter(None);
        invalid_heartbeat.cache_heartbeat_interval = -1;
        assert!(matches!(
            system.config_agent("missing", invalid_heartbeat).await,
            Err(ConfigAgentError::InvalidCacheHeartbeatInterval)
        ));
        let mut invalid_heartbeat = config_parameter(None);
        invalid_heartbeat.cache_heartbeat_minimal_context = -1;
        assert!(matches!(
            system.config_agent("missing", invalid_heartbeat).await,
            Err(ConfigAgentError::InvalidCacheHeartbeatMinimalContext)
        ));
        assert!(matches!(
            system
                .config_agent("missing", config_parameter(Some("")))
                .await,
            Err(ConfigAgentError::EmptyKey)
        ));
        assert!(matches!(
            system
                .config_agent("missing", config_parameter(Some("bad\nkey")))
                .await,
            Err(ConfigAgentError::InvalidKey(_))
        ));
        assert!(matches!(
            system
                .config_agent("missing", config_parameter(Some("valid key")))
                .await,
            Err(ConfigAgentError::AgentNotFound { .. })
        ));
    }

    #[tokio::test]
    async fn config_agent_updates_offline_agent_and_publishes_event() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "offline", false, AgentActorState::NoActor, false).await;
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("offline".to_owned()),
                    context_size: Set(42),
                    last_inference_request_time: Set(Some(10)),
                    last_cache_heartbeat_time: Set(Some(20)),
                    max_cache_heartbeat_time: Set(Some(123_456)),
                    ..Default::default()
                }
                .update(transaction)
                .await
            })
            .await
            .unwrap();
        let mut events = system.server_event_hub().subscribe();

        let mut parameter = config_parameter(None);
        parameter.auto_mode = true;
        let configured = system.config_agent("offline", parameter).await.unwrap();
        assert_eq!(configured.provider_id, "commandcode");
        assert_eq!(configured.model_id, "deepseek/deepseek-v4.1-flash");
        assert_eq!(configured.preset.to_string(), Preset::High.to_string());
        assert_eq!(configured.network_parameter.connection_timeout, 2000);
        assert_eq!(configured.network_error_retry, 1);
        assert_eq!(configured.server_error_retry, 2);
        assert_eq!(configured.malformed_output_retry, 3);
        assert_eq!(configured.cache_heartbeat_interval, 10);
        assert_eq!(configured.cache_heartbeat_minimal_context, 100);
        assert!(configured.auto_mode);
        assert_eq!(configured.max_cache_heartbeat_time, Some(123_456));
        assert_eq!(configured.context_size, 0);
        assert_eq!(configured.last_inference_request_time, None);
        assert_eq!(configured.last_cache_heartbeat_time, None);
        assert_eq!(
            configured.network_parameter.non_streaming_response_timeout,
            5000
        );

        let stored = stored_agent(&system, "offline").await;
        assert_eq!(stored.key_ref, "shared key");
        assert_eq!(stored.provider_id, "commandcode");
        assert_eq!(stored.model_id, "deepseek/deepseek-v4.1-flash");
        assert!(matches!(
            events.try_recv(),
            Ok(ServerEvent::AgentUpdate { agent }) if agent.id == "offline"
        ));
    }

    #[tokio::test]
    async fn config_agent_rejects_missing_running_and_archived_agents() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "running", true, AgentActorState::Running, false).await;
        insert_agent(&system, "archived", false, AgentActorState::NoActor, true).await;

        assert!(matches!(
            system
                .config_agent("running", config_parameter(Some("new key")))
                .await,
            Err(ConfigAgentError::AgentRunning { .. })
        ));
        assert!(matches!(
            system
                .config_agent("archived", config_parameter(None))
                .await,
            Err(ConfigAgentError::AgentArchived { .. })
        ));
        assert!(matches!(
            system.config_agent("missing", config_parameter(None)).await,
            Err(ConfigAgentError::AgentNotFound { .. })
        ));

        let running = stored_agent(&system, "running").await;
        assert_eq!(running.provider_id, "unused");
        assert_eq!(running.key_ref, "shared key");
    }

    #[tokio::test]
    async fn toggle_cache_heartbeat_updates_online_agent_and_publishes_event() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "running", true, AgentActorState::Running, false).await;
        insert_agent(&system, "archived", false, AgentActorState::NoActor, true).await;
        let mut events = system.server_event_hub().subscribe();

        let enabled = system
            .toggle_cache_heartbeat("running", Some(2_000_000_000_000))
            .await
            .unwrap();
        assert_eq!(enabled.max_cache_heartbeat_time, Some(2_000_000_000_000));
        assert!(enabled.actor_running);
        assert_eq!(enabled.actor_state, AgentActorState::Running);
        assert!(matches!(
            events.try_recv(),
            Ok(ServerEvent::AgentUpdate { agent })
                if agent.id == "running"
                    && agent.max_cache_heartbeat_time == Some(2_000_000_000_000)
        ));

        let disabled = system
            .toggle_cache_heartbeat("running", None)
            .await
            .unwrap();
        assert_eq!(disabled.max_cache_heartbeat_time, None);
        assert!(matches!(
            system.toggle_cache_heartbeat("missing", None).await,
            Err(ToggleCacheHeartbeatError::AgentNotFound { .. })
        ));
        assert!(matches!(
            system.toggle_cache_heartbeat("archived", None).await,
            Err(ToggleCacheHeartbeatError::AgentArchived { .. })
        ));
    }

    #[tokio::test]
    async fn archive_checks_async_tool_results_in_one_query() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "agent", false, AgentActorState::NoActor, false).await;
        system
            .persistence()
            .transaction(async |transaction| {
                let call = entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    message_type: Set(AbstractMessageType::ToolCall.to_string()),
                    text: Set(None),
                    tool_call_id: Set(Some("call".to_owned())),
                    tool_name: Set(Some("shell".to_owned())),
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

        assert!(matches!(
            system.archive_agent("agent").await,
            Err(ArchiveAgentError::AgentHasRunningAsyncTool { .. })
        ));

        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    cut_in: Set(true),
                    message_type: Set(AbstractMessageType::User.to_string()),
                    text: Set(Some("finished".to_owned())),
                    async_tool_execution_id: Set(Some("async-execution".to_owned())),
                    created_at: Set(1),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();
        assert!(system.archive_agent("agent").await.is_ok());
    }

    #[tokio::test]
    async fn archive_unarchive_and_list_agents() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "offline", false, AgentActorState::NoActor, false).await;
        insert_agent(&system, "running", true, AgentActorState::Running, false).await;
        system
            .persistence()
            .transaction(async |transaction| {
                for (id, created_at) in [("offline", 1), ("running", 2)] {
                    entity::agent::ActiveModel {
                        id: Set(id.to_owned()),
                        created_at: Set(created_at),
                        ..Default::default()
                    }
                    .update(transaction)
                    .await?;
                }
                Ok::<_, sea_orm::DbErr>(())
            })
            .await
            .unwrap();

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
        assert_eq!(
            agents
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<Vec<_>>(),
            ["running", "offline"]
        );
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
        assert!(!unarchived.actor_running);
        assert!(matches!(unarchived.actor_state, AgentActorState::NoActor));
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
    async fn unarchive_with_user_inbox_spawns_actor() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_agent(&system, "archived", false, AgentActorState::NoActor, true).await;
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("archived".to_owned()),
                    error: Set(Some("old error".to_owned())),
                    ..Default::default()
                }
                .update(transaction)
                .await?;
                entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("archived".to_owned()),
                    cut_in: Set(false),
                    message_type: Set(AbstractMessageType::User.to_string()),
                    text: Set(Some("pending message".to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await
            })
            .await
            .unwrap();

        let unarchived = system.unarchive_agent("archived").await.unwrap();
        assert!(!unarchived.archived);
        assert!(unarchived.actor_running);
        assert!(matches!(unarchived.actor_state, AgentActorState::Running));
        assert_eq!(unarchived.error, None);

        let terminal = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let agent = stored_agent(&system, "archived").await;
                if !agent.actor_running {
                    break agent;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(terminal.actor_state, AgentActorState::NoActor.to_string());
        assert!(terminal.error.unwrap().contains("unknown provider"));

        let (inbox_count, message_count) = system
            .persistence()
            .transaction(async |transaction| {
                Ok::<_, sea_orm::DbErr>((
                    entity::agent_inbox::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                    entity::agent_message::Entity::find()
                        .all(transaction)
                        .await?
                        .len(),
                ))
            })
            .await
            .unwrap();
        assert_eq!(inbox_count, 0);
        assert_eq!(message_count, 1);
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
                    cut_in: Set(false),
                    message_type: Set("User".to_owned()),
                    text: Set(Some("inbox".to_owned())),
                    async_tool_execution_id: Set(None),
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

    #[tokio::test]
    async fn child_agents_preserve_forest_names_and_system_prompts() {
        let directory = tempfile::tempdir().unwrap();
        let system = System::new(&database_url(&directory)).await.unwrap();
        insert_shared_key_preset(&system).await;
        let root = system
            .create_agent(
                "root",
                "shared key preset",
                directory.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(root.parent_id, None);
        let root_snapshot = system.get_agent_snapshot(&root.id).await.unwrap();
        assert_eq!(root_snapshot.message.len(), 1);
        assert!(matches!(
            root_snapshot.message[0].message_type,
            AbstractMessageType::System
        ));
        assert!(
            root_snapshot.message[0]
                .text
                .as_deref()
                .unwrap()
                .contains("你的名称是“root”")
        );

        let child = system
            .create_child_agent(&root.id, "child", "shared key preset")
            .await
            .unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(root.id.as_str()));
        for (parent_id, name) in [(root.id.as_str(), "child"), (root.id.as_str(), "root")] {
            assert!(matches!(
                system
                    .create_child_agent(parent_id, name, "shared key preset")
                    .await,
                Err(CreateAgentError::DuplicateAgentName { .. })
            ));
        }
        // 新根会成为 root 的平级，因此也不能与 root 的直接子级重名。
        assert!(matches!(
            system
                .create_agent(
                    "child",
                    "shared key preset",
                    directory.path().to_str().unwrap(),
                )
                .await,
            Err(CreateAgentError::DuplicateAgentName { .. })
        ));
        assert!(matches!(
            system
                .create_agent(
                    "root",
                    "shared key preset",
                    directory.path().to_str().unwrap(),
                )
                .await,
            Err(CreateAgentError::DuplicateAgentName { .. })
        ));
        let other = system
            .create_agent(
                "other",
                "shared key preset",
                directory.path().to_str().unwrap(),
            )
            .await
            .unwrap();
        assert!(matches!(
            system
                .create_child_agent(&root.id, "other", "shared key preset")
                .await,
            Err(CreateAgentError::DuplicateAgentName { .. })
        ));

        // 唯一性是闭邻域规则而非全局名称锁；不相邻的分支可以复用名称。
        let grandchild = system
            .create_child_agent(&child.id, "other", "shared key preset")
            .await
            .unwrap();
        assert_eq!(grandchild.parent_id.as_deref(), Some(child.id.as_str()));
        let neighbourhood = system.list_closed_neighbourhood(&root.id).await.unwrap();
        assert!(neighbourhood.parent.is_none());
        assert_eq!(neighbourhood.agent.id, root.id);
        assert_eq!(
            neighbourhood
                .siblings
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<Vec<_>>(),
            [other.id.as_str()]
        );
        assert_eq!(
            neighbourhood
                .children
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<Vec<_>>(),
            [child.id.as_str()]
        );

        system.archive_agent(&root.id).await.unwrap();
        assert!(matches!(
            system.delete_agent(&root.id).await,
            Err(DeleteAgentError::AgentHasChildren { .. })
        ));
    }
}
