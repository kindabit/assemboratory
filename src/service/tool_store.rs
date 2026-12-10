//! 本模块只负责提供工具元数据、执行工具并提供相关的数据类型支持，异步工具的调度由 async_tool_supervisor 模块负责
//!
//! 工具交互只存在于内存：Agent Actor 在创建 tool_execution 记录之前先完成交互，
//! 交互未结算时进程直接退出不会留下任何需要清理的东西。

mod built_in;
mod mcp;
mod types;
mod util;

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::atomic::{AtomicI64, Ordering},
};

use serde_json::Value;
use thiserror::Error;
use tokio::sync::{Mutex, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{System, service::agent_event_hub::AgentEvent};

pub use mcp::InitializeMcpToolsError;
pub use types::*;
pub(crate) use util::*;

pub struct ToolStore {
    definitions: Vec<ToolDefinition>,

    mcp_clients: Vec<mcp::McpClient>,

    shells: Vec<built_in::shell::ShellSpec>,

    /// 指定 agent 有一系列正在等待处理的交互
    /// map<agent id, map<interaction id, interaction>>
    ///
    /// 登记、发布事件和结算在同一个临界区内完成，保证 NewInteraction 不会晚于它的 InteractionResolved
    interactions: Mutex<HashMap<String, HashMap<i64, WaitingInteraction>>>,
    next_interaction_id: AtomicI64,
}

impl ToolStore {
    /// 创建 Agent 时快照当前全部工具元数据，之后的推理请求不再查询 ToolStore。
    pub fn tool_specs(&self) -> Vec<ToolSpec> {
        self.definitions.iter().map(ToolDefinition::spec).collect()
    }

    /// 准备指定名称的工具调用，由 Agent Actor 决定如何驱动返回的执行方式。
    ///
    /// `system` 让工具具有对系统自身的控制能力，工具在执行过程中只能调用 System 的公开接口
    /// `agent_id` 是发起工具调用的 Agent。
    /// `parameter` 是 Agent Actor 只解析一次的工具参数。
    /// 工具自身执行失败以及工具自身 panic 均转换为面向模型的错误结果。
    pub fn execute(
        &self,
        system: System,
        agent_id: &str,
        name: &str,
        parameter: Value,
        cancel: CancellationToken,
    ) -> Result<ToolExecOutcome, ToolStoreExecuteError> {
        let tool_title = tool_title(&parameter);
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| ToolStoreExecuteError::NoSuchTool {
                name: name.to_owned(),
            })?;

        // Sync 和 Async 的执行阶段都隔离 Future panic；准备阶段 panic 直接向外传播。
        let outcome = (definition.exec)(system, agent_id.to_owned(), parameter, cancel);
        Ok(match outcome {
            ToolExecOutcome::Sync(task) => ToolExecOutcome::Sync(catch_tool_panic(task)),
            ToolExecOutcome::Async {
                mut receipt, task, ..
            } => {
                let title = tool_title
                    .filter(|title| !title.trim().is_empty())
                    .ok_or_else(|| ToolStoreExecuteError::MissingAsyncToolTitle {
                        name: name.to_owned(),
                    })?;
                receipt.text = crate::service::prompt::fill_tool_receipt();
                ToolExecOutcome::Async {
                    title,
                    receipt,
                    task: catch_tool_panic(task),
                }
            }
        })
    }

    /// 预检指定名称的工具调用，由 Agent Actor 在交互完成之后、创建 tool_execution 记录之前调用
    ///
    /// 返回 [`Ok(Some)`] 表示工具不需要再执行，由 Agent Actor 直接把结果作为 ToolResult；
    /// 返回 [`Ok(None)`] 才继续调用 [`Self::execute`]；返回 [`Err`] 表示工具不存在、参数非法、
    /// 交互结果的变体与交互不匹配或工具自己拒绝交互结果，由 Agent Actor 回填面向模型的错误结果。
    /// 预检不产生任何工具副作用。
    /// `parameter` 只读，不会被克隆；`interaction_result` 是 [`Self::interaction`] 获得的交互结果，由工具自己决定如何使用。
    pub fn preflight(
        &self,
        system: System,
        agent_id: &str,
        name: &str,
        parameter: &Value,
        interaction_result: InteractionResult,
    ) -> Result<Option<RawToolResult>, PreflightError> {
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| PreflightError::NoSuchTool {
                name: name.to_owned(),
            })?;
        (definition.preflight)(system, agent_id.to_owned(), parameter, interaction_result)
    }

    /// 指定 Agent 执行指定工具的交互行为，该函数返回就代表交互完成
    ///
    /// 调用 [`ToolDefinition::interact`] 创建 Interaction 、发布 AgentEvent::NewInteraction 事件并等待 Interaction 被结算
    /// 工具不存在、参数非法或工具自己无法准备交互时不会发起任何交互，直接返回错误。
    /// `parameter` 只读，不会被克隆。
    pub async fn interaction(
        &self,
        system: System,
        agent_id: &str,
        name: &str,
        parameter: &Value,
    ) -> Result<InteractionResult, InteractionError> {
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.name == name)
            .ok_or_else(|| InteractionError::NoSuchTool {
                name: name.to_owned(),
            })?;
        let interaction = (definition.interact)(system.clone(), agent_id.to_owned(), parameter)?;
        if matches!(interaction, Interaction::None) {
            return Ok(InteractionResult::None);
        }
        let policy = system
            .get_agent_tool_policy(agent_id)
            .await
            .map_err(|error| InteractionError::FailToLoadAgentToolPolicy {
                agent_id: agent_id.to_owned(),
                error: error.to_string(),
            })?;
        if policy.auto_mode {
            return match interaction {
                Interaction::Approval { .. } => Ok(InteractionResult::Approval {
                    is_approved: true,
                    reject_reason: String::new(),
                }),
                Interaction::Question { .. } => Err(InteractionError::AutoModeInteraction {
                    name: name.to_owned(),
                }),
                Interaction::None => unreachable!("none interactions returned above"),
            };
        }
        if matches!(interaction, Interaction::Approval { .. })
            && let Some(approval_path) = definition.approval_path
            && let Some(path) = approval_path(parameter)
            && path_is_within_cwd(&policy.cwd, path)
        {
            // cwd 内的路径只豁免用户等待，仍走工具自己的预检与执行流程。
            return Ok(InteractionResult::Approval {
                is_approved: true,
                reject_reason: String::new(),
            });
        }
        let (_interaction_id, response) = self
            .register_interaction(&system, agent_id, interaction)
            .await;
        response.await.map_err(|_| InteractionError::Aborted {
            agent_id: agent_id.to_owned(),
        })
    }

    /// 结算指定 Agent 的指定 Interaction
    ///
    /// 发布 AgentEvent::InteractionResolved 并使对应的 [`Self::interaction`] 方法返回
    pub async fn resolve_interaction(
        &self,
        system: System,
        agent_id: &str,
        interaction_id: i64,
        interaction_result: InteractionResult,
    ) -> Result<(), ResolveInteractionError> {
        let mut interactions = self.interactions.lock().await;
        let waiting = interactions
            .get(agent_id)
            .and_then(|pending| pending.get(&interaction_id))
            .ok_or_else(|| ResolveInteractionError::InteractionNotFound {
                agent_id: agent_id.to_owned(),
                interaction_id,
            })?;
        if !waiting.interaction.accepts(&interaction_result) {
            // 变体不匹配的结算不消费交互，正确的结算仍可随后到达。
            return Err(ResolveInteractionError::ResultVariantMismatch {
                agent_id: agent_id.to_owned(),
                interaction_id,
            });
        }
        let waiting = remove_interaction(&mut interactions, agent_id, interaction_id)
            .expect("the interaction was just found");
        if let Err(error) = system
            .agent_event_hub()
            .publish(agent_id, AgentEvent::InteractionResolved { interaction_id })
            .await
        {
            // 事件无法送达不影响已经完成的结算，客户端会在下一次快照里看到交互消失。
            tracing::warn!(
                %agent_id,
                interaction_id,
                %error,
                "failed to publish the resolved interaction event"
            );
        }
        drop(interactions);
        // 等待方已经消失时无人接收结果，交互本身已经结算。
        let _ = waiting.responder.send(interaction_result);
        Ok(())
    }

    /// 列出指定 Agent 尚未结算的交互，按 interaction_id 升序
    pub async fn interactions(&self, agent_id: &str) -> Vec<PendingInteraction> {
        let interactions = self.interactions.lock().await;
        let mut pending: Vec<_> = interactions
            .get(agent_id)
            .map(|pending| {
                pending
                    .iter()
                    .map(|(interaction_id, waiting)| PendingInteraction {
                        interaction_id: *interaction_id,
                        interaction: waiting.interaction.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        pending.sort_by_key(|pending| pending.interaction_id);
        pending
    }

    /// 撤回全部尚未结算的交互，并使所有等待方返回 [`InteractionError::Aborted`]
    ///
    /// 只在服务器进入关闭流程时调用；此时没有客户端可以结算交互，撤回的交互不再发布事件。
    pub async fn abort_interactions(&self) {
        self.interactions.lock().await.clear();
    }

    pub(crate) async fn shutdown_mcp(&self) {
        for client in &self.mcp_clients {
            client.shutdown().await;
        }
    }

    /// 登记一条等待结算的交互并发布 AgentEvent::NewInteraction 事件
    ///
    /// 事件无法送达时交互继续保留并等待结算，用户下一次打开页面时可以从快照里看到它
    async fn register_interaction(
        &self,
        system: &System,
        agent_id: &str,
        interaction: Interaction,
    ) -> (i64, oneshot::Receiver<InteractionResult>) {
        let (responder, response) = oneshot::channel();
        let interaction_id = self.next_interaction_id.fetch_add(1, Ordering::Relaxed);
        let mut interactions = self.interactions.lock().await;
        interactions.entry(agent_id.to_owned()).or_default().insert(
            interaction_id,
            WaitingInteraction {
                interaction: interaction.clone(),
                responder,
            },
        );
        if let Err(error) = system
            .agent_event_hub()
            .publish(
                agent_id,
                AgentEvent::NewInteraction {
                    interaction: PendingInteraction {
                        interaction_id,
                        interaction,
                    },
                },
            )
            .await
        {
            tracing::warn!(
                %agent_id,
                interaction_id,
                %error,
                "failed to publish the new interaction event; it stays pending for the next snapshot"
            );
        }
        drop(interactions);
        (interaction_id, response)
    }

    #[cfg(test)]
    pub(crate) async fn register_interaction_for_test(
        &self,
        system: &System,
        agent_id: &str,
        interaction: Interaction,
    ) -> (i64, oneshot::Receiver<InteractionResult>) {
        self.register_interaction(system, agent_id, interaction)
            .await
    }

    fn shell_spec(&self, name: &str) -> Option<built_in::shell::ShellSpec> {
        self.shells.iter().find(|shell| shell.name == name).cloned()
    }
}

/// 移除一条等待结算的交互，并回收已经空掉的 Agent 条目
fn remove_interaction(
    interactions: &mut HashMap<String, HashMap<i64, WaitingInteraction>>,
    agent_id: &str,
    interaction_id: i64,
) -> Option<WaitingInteraction> {
    let removed = interactions
        .get_mut(agent_id)
        .and_then(|pending| pending.remove(&interaction_id));
    if interactions
        .get(agent_id)
        .is_some_and(|pending| pending.is_empty())
    {
        interactions.remove(agent_id);
    }
    removed
}

/// 参数不是合法 JSON 时面向模型的结果，由 Agent Actor 在解析工具参数失败时使用
pub(in crate::service) fn invalid_parameter_result(
    tool_name: &str,
    error: &serde_json::Error,
) -> RawToolResult {
    RawToolResult {
        text: crate::service::prompt::fill_tool_error(
            tool_name,
            None,
            &format!("工具参数非法，必须是有效的 JSON：{error}"),
        ),
        media_list: Vec::new(),
    }
}

/// 从已解析的参数中提取标题。正常执行只在 `execute` 中调用一次；
/// `pub(in crate::service)` 是为了让异步工具监管器在进程重启后的 recover 中恢复标题。
pub(in crate::service) fn tool_title(parameter: &Value) -> Option<String> {
    parameter
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

pub(crate) fn create_builtin_tool_store() -> ToolStore {
    // 只在 System 启动时探测 Shell，并将实际可用的类型填进工具描述。
    let shells = built_in::shell::detect_shells();
    ToolStore {
        definitions: vec![
            built_in::list_agent_presets::list_agent_presets(),
            built_in::list_closed_neighbourhood::list_closed_neighbourhood(),
            built_in::spawn_child_agent::spawn_child_agent(),
            built_in::command_child_agent::command_child_agent(),
            built_in::read_media::read_media(),
            built_in::read_text::read_text(),
            built_in::grep::grep(),
            built_in::glob::glob(),
            built_in::edit_line::edit_line(),
            built_in::replace::replace(),
            built_in::write::write(),
            built_in::shell::shell(&shells),
            built_in::web_fetch::web_fetch(),
            built_in::question::question(),
        ],
        mcp_clients: Vec::new(),
        shells,
        interactions: Mutex::new(HashMap::new()),
        next_interaction_id: AtomicI64::new(1),
    }
}

pub async fn create_tool_store(path: Option<&Path>) -> Result<ToolStore, CreateToolStoreError> {
    let mut store = create_builtin_tool_store();
    let (mcp_clients, dynamic_definitions) = match path {
        Some(path) => mcp::initialize_mcp_tools(path).await?,
        None => (Vec::new(), Vec::new()),
    };
    let mut names: HashSet<String> = store
        .definitions
        .iter()
        .map(|definition| definition.name.clone())
        .collect();
    for definition in dynamic_definitions {
        if !names.insert(definition.name.clone()) {
            let name = definition.name.clone();
            for client in &mcp_clients {
                client.shutdown().await;
            }
            return Err(CreateToolStoreError::DuplicateToolName { name });
        }
        store.definitions.push(definition);
    }
    store.mcp_clients = mcp_clients;
    Ok(store)
}

#[derive(Error, Debug)]
pub enum ToolStoreExecuteError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
    #[error("asynchronous tool {name} did not provide a title")]
    MissingAsyncToolTitle { name: String },
}

#[derive(Error, Debug)]
pub enum InteractionError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
    #[error("invalid parameters of tool {name}: {error}")]
    InvalidParameter { name: String, error: String },
    #[error("failed to load tool policy for agent {agent_id}: {error}")]
    FailToLoadAgentToolPolicy { agent_id: String, error: String },
    #[error("tool {name} cannot wait for user interaction in auto mode")]
    AutoModeInteraction { name: String },
    /// 等待交互期间交互被撤回，只会在服务器进入关闭流程时出现
    #[error("tool interaction of agent {agent_id} was aborted")]
    Aborted { agent_id: String },
}

#[derive(Error, Debug)]
pub enum PreflightError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
    #[error("invalid parameters of tool {name}: {error}")]
    InvalidParameter { name: String, error: String },
    #[error("tool {name} does not accept this interaction result")]
    ResultVariantMismatch { name: String },
    /// 工具自己定义的预检错误，例如交互结果的数据结构与交互声明的内容不一致
    #[error("tool {name} rejected the interaction result: {error}")]
    Tool { name: String, error: String },
}

#[derive(Error, Debug)]
pub enum ResolveInteractionError {
    #[error("interaction {interaction_id} does not exist for agent {agent_id}")]
    InteractionNotFound {
        agent_id: String,
        interaction_id: i64,
    },
    #[error(
        "interaction {interaction_id} of agent {agent_id} does not accept this interaction result"
    )]
    ResultVariantMismatch {
        agent_id: String,
        interaction_id: i64,
    },
}

#[derive(Error, Debug)]
pub enum CreateToolStoreError {
    #[error(transparent)]
    InitializeMcpTools(#[from] InitializeMcpToolsError),
    #[error("duplicate tool name: {name}")]
    DuplicateToolName { name: String },
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use sea_orm::{ActiveModelTrait, ActiveValue::Set};
    use serde_json::json;

    use super::*;
    use crate::service::{
        agent_actor::AgentActorState,
        agent_event_hub::AgentEvent,
        persistence::entity,
        provider_store::types::{Format, Preset},
    };

    type TestExec = fn(System, String, Value, CancellationToken) -> ToolExecOutcome;

    fn store_with_exec(exec: TestExec) -> ToolStore {
        store_with_definition(exec, no_interaction, no_preflight)
    }

    fn store_with_exec_and_interact(exec: TestExec, interact: Interact) -> ToolStore {
        store_with_definition(exec, interact, no_preflight)
    }

    fn store_with_definition(
        exec: TestExec,
        interact: Interact,
        preflight: Preflight,
    ) -> ToolStore {
        ToolStore {
            definitions: vec![ToolDefinition {
                name: "panic_tool".to_owned(),
                description: String::new(),
                parameters_schema: Value::Null,
                exec: Arc::new(exec),
                interact,
                approval_path: None,
                preflight,
            }],
            mcp_clients: Vec::new(),
            shells: Vec::new(),
            interactions: Mutex::new(HashMap::new()),
            next_interaction_id: AtomicI64::new(1),
        }
    }

    fn prepare_panic(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        panic!("sync panic")
    }

    fn future_panic(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Sync(Box::pin(async { panic!("async panic") }))
    }

    fn async_without_title(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Async {
            title: String::new(),
            receipt: RawToolResult {
                text: String::new(),
                media_list: Vec::new(),
            },
            task: Box::pin(async { None }),
        }
    }

    fn executed(
        _system: System,
        _agent_id: String,
        _parameter: Value,
        _cancel: CancellationToken,
    ) -> ToolExecOutcome {
        ToolExecOutcome::Sync(Box::pin(async { text_result("executed") }))
    }

    fn approval_interact(
        _system: System,
        _agent_id: String,
        parameter: &Value,
    ) -> Result<Interaction, InteractionError> {
        Ok(Interaction::Approval {
            message: format!("approve {parameter}"),
        })
    }

    fn test_approval_path(parameters: &Value) -> Option<&Path> {
        parameters.get("path")?.as_str().map(Path::new)
    }

    fn question_interact(
        _system: System,
        _agent_id: String,
        _parameter: &Value,
    ) -> Result<Interaction, InteractionError> {
        Ok(language_question())
    }

    fn invalid_parameter_interact(
        _system: System,
        _agent_id: String,
        _parameter: &Value,
    ) -> Result<Interaction, InteractionError> {
        Err(InteractionError::InvalidParameter {
            name: "panic_tool".to_owned(),
            error: "参数 path 非法".to_owned(),
        })
    }

    fn approval(message: &str) -> Interaction {
        Interaction::Approval {
            message: message.to_owned(),
        }
    }

    fn approval_preflight(
        _system: System,
        _agent_id: String,
        parameter: &Value,
        interaction_result: InteractionResult,
    ) -> Result<Option<RawToolResult>, PreflightError> {
        let InteractionResult::Approval {
            is_approved,
            reject_reason,
        } = interaction_result
        else {
            return Err(PreflightError::ResultVariantMismatch {
                name: "panic_tool".to_owned(),
            });
        };
        Ok(rejected_by_approval(
            "panic_tool",
            parameter,
            is_approved,
            reject_reason,
        ))
    }

    fn approved(reject_reason: &str) -> InteractionResult {
        InteractionResult::Approval {
            is_approved: true,
            reject_reason: reject_reason.to_owned(),
        }
    }

    fn rejected(reject_reason: &str) -> InteractionResult {
        InteractionResult::Approval {
            is_approved: false,
            reject_reason: reject_reason.to_owned(),
        }
    }

    fn language_question() -> Interaction {
        Interaction::Question {
            questions: vec![Question {
                brief: "使用哪个语言？".to_owned(),
                detail: None,
                options: vec![
                    QuestionOption {
                        brief: "Rust".to_owned(),
                        detail: None,
                    },
                    QuestionOption {
                        brief: "Go".to_owned(),
                        detail: None,
                    },
                ],
                multiple: Some(false),
            }],
        }
    }

    fn answered(selected_options: &[usize], free_answer: &str) -> QuestionAnswer {
        QuestionAnswer {
            selected_options: selected_options.to_vec(),
            free_answer: free_answer.to_owned(),
        }
    }

    async fn system_with_agent(agent_id: &str, auto_mode: bool) -> System {
        let system = System::new("sqlite::memory:").await.unwrap();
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
                    auto_mode: Set(auto_mode),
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
        system
    }

    async fn system_with_topic(agent_id: &str) -> System {
        let system = system_with_agent(agent_id, false).await;
        system
            .agent_event_hub()
            .create_topic(agent_id)
            .await
            .unwrap();
        system
    }

    async fn execute_sync(
        store: &ToolStore,
        name: &str,
        parameter: Value,
    ) -> Result<RawToolResult, String> {
        let system = System::new("sqlite::memory:").await.unwrap();
        let outcome = store
            .execute(system, "agent", name, parameter, CancellationToken::new())
            .unwrap();
        let ToolExecOutcome::Sync(task) = outcome else {
            panic!("expected synchronous tool execution");
        };
        task.await.unwrap()
    }

    async fn execute_sync_error(store: &ToolStore, name: &str, parameter: Value) -> String {
        match execute_sync(store, name, parameter).await {
            Ok(_) => panic!("expected tool execution to fail"),
            Err(error) => error,
        }
    }

    /// 等待交互登记完成，返回它的 interaction_id
    async fn wait_for_pending_interaction(store: &ToolStore, agent_id: &str) -> i64 {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(pending) = store.interactions(agent_id).await.first() {
                    break pending.interaction_id;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the interaction was never registered")
    }

    #[tokio::test]
    async fn converts_tool_future_panics_to_errors() {
        let error =
            execute_sync_error(&store_with_exec(future_panic), "panic_tool", json!({})).await;
        assert_eq!(error, "发生 panic：async panic");
    }

    #[tokio::test]
    #[should_panic(expected = "sync panic")]
    async fn prepare_phase_panics_propagate_to_the_caller() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let _ = store_with_exec(prepare_panic).execute(
            system,
            "agent",
            "panic_tool",
            json!({}),
            CancellationToken::new(),
        );
    }

    #[tokio::test]
    async fn rejects_async_outcomes_without_titles() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let error = match store_with_exec(async_without_title).execute(
            system,
            "agent",
            "panic_tool",
            json!({}),
            CancellationToken::new(),
        ) {
            Ok(_) => panic!("expected a missing title error"),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            ToolStoreExecuteError::MissingAsyncToolTitle { name } if name == "panic_tool"
        ));
    }

    #[tokio::test]
    async fn returns_tool_parameter_errors_as_errors() {
        let error =
            execute_sync_error(&create_builtin_tool_store(), "read_text", Value::Null).await;
        assert_eq!(error, "参数非法，工具参数必须是 JSON 对象");
    }

    #[test]
    fn registers_agent_and_local_tools() {
        let store = create_builtin_tool_store();
        for expected in [
            "list_agent_presets",
            "list_closed_neighbourhood",
            "spawn_child_agent",
            "command_child_agent",
            "read_media",
            "read_text",
            "grep",
            "glob",
            "edit_line",
            "replace",
            "write",
            "shell",
            "web_fetch",
            "question",
        ] {
            assert!(
                store
                    .definitions
                    .iter()
                    .any(|definition| definition.name == expected),
                "missing tool {expected}"
            );
        }
    }

    #[test]
    fn captures_all_current_tool_specs_in_definition_order() {
        let store = create_builtin_tool_store();
        let specs = store.tool_specs();
        let expected: Vec<_> = store.definitions.iter().map(ToolDefinition::spec).collect();
        assert_eq!(specs, expected);
    }

    #[tokio::test]
    async fn tools_without_interaction_do_not_register_anything() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec(executed);
        let result = store
            .interaction(system.clone(), "agent", "panic_tool", &json!({}))
            .await
            .unwrap();
        assert!(matches!(result, InteractionResult::None));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn interaction_reports_unknown_tools_and_invalid_parameters_without_registering() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec_and_interact(executed, invalid_parameter_interact);
        let Err(error) = store
            .interaction(system.clone(), "agent", "missing_tool", &json!({}))
            .await
        else {
            panic!("an unknown tool must not have an interaction");
        };
        assert!(matches!(
            error,
            InteractionError::NoSuchTool { name } if name == "missing_tool"
        ));

        let Err(error) = store
            .interaction(system.clone(), "agent", "panic_tool", &json!({}))
            .await
        else {
            panic!("invalid parameters must not have an interaction");
        };
        assert!(matches!(
            error,
            InteractionError::InvalidParameter { name, error }
                if name == "panic_tool" && error == "参数 path 非法"
        ));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn auto_mode_approves_without_registering_and_rejects_user_questions() {
        let system = system_with_agent("agent", true).await;
        let store = store_with_exec_and_interact(executed, approval_interact);
        let result = store
            .interaction(system.clone(), "agent", "panic_tool", &json!({}))
            .await
            .unwrap();
        assert!(matches!(
            result,
            InteractionResult::Approval {
                is_approved: true,
                ..
            }
        ));
        assert!(store.interactions("agent").await.is_empty());

        let store = store_with_exec_and_interact(executed, question_interact);
        let Err(error) = store
            .interaction(system, "agent", "panic_tool", &json!({}))
            .await
        else {
            panic!("auto mode must reject a user question");
        };
        assert!(matches!(
            error,
            InteractionError::AutoModeInteraction { name } if name == "panic_tool"
        ));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn normalized_paths_inside_cwd_skip_approval_but_outside_paths_still_wait() {
        let system = system_with_topic("agent").await;
        let mut store = store_with_exec_and_interact(executed, approval_interact);
        store.definitions[0].approval_path = Some(test_approval_path);

        let result = store
            .interaction(
                system.clone(),
                "agent",
                "panic_tool",
                &json!({ "path": "nested/../README.md" }),
            )
            .await
            .unwrap();
        assert!(matches!(
            result,
            InteractionResult::Approval {
                is_approved: true,
                ..
            }
        ));
        assert!(store.interactions("agent").await.is_empty());

        let store = Arc::new(store);
        let waiting = tokio::spawn({
            let store = store.clone();
            let system = system.clone();
            async move {
                store
                    .interaction(
                        system,
                        "agent",
                        "panic_tool",
                        &json!({ "path": "../outside.txt" }),
                    )
                    .await
            }
        });
        let interaction_id = wait_for_pending_interaction(&store, "agent").await;
        store
            .resolve_interaction(system, "agent", interaction_id, rejected("outside"))
            .await
            .unwrap();
        assert!(matches!(
            waiting.await.unwrap(),
            Ok(InteractionResult::Approval {
                is_approved: false,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn interaction_waits_until_it_is_resolved() {
        let system = system_with_topic("agent").await;
        let mut events = system.agent_event_hub().subscribe("agent").await.unwrap();
        let store = Arc::new(store_with_exec_and_interact(executed, approval_interact));
        let waiting = tokio::spawn({
            let store = store.clone();
            let system = system.clone();
            async move {
                store
                    .interaction(
                        system,
                        "agent",
                        "panic_tool",
                        &json!({ "path": "README.md" }),
                    )
                    .await
            }
        });

        let interaction_id = wait_for_pending_interaction(&store, "agent").await;
        assert!(!waiting.is_finished());
        let pending = store.interactions("agent").await;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].interaction_id, interaction_id);
        assert!(matches!(
            &pending[0].interaction,
            Interaction::Approval { message } if message == r#"approve {"path":"README.md"}"#
        ));
        let AgentEvent::NewInteraction { interaction } = events.try_recv().unwrap() else {
            panic!("expected a new interaction event");
        };
        assert_eq!(interaction.interaction_id, interaction_id);

        store
            .resolve_interaction(system.clone(), "agent", interaction_id, approved(""))
            .await
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the interaction did not finish")
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            InteractionResult::Approval {
                is_approved: true,
                ..
            }
        ));
        assert!(matches!(
            events.try_recv().unwrap(),
            AgentEvent::InteractionResolved { interaction_id: id } if id == interaction_id
        ));
        assert!(store.interactions("agent").await.is_empty());
        // 同一个交互不能被结算两次
        assert!(matches!(
            store
                .resolve_interaction(system, "agent", interaction_id, approved(""))
                .await,
            Err(ResolveInteractionError::InteractionNotFound { .. })
        ));
    }

    #[tokio::test]
    async fn resolve_rejects_a_result_of_another_variant_without_settling() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec(executed);
        let (interaction_id, response) = store
            .register_interaction(&system, "agent", approval("run shell"))
            .await;

        let error = store
            .resolve_interaction(
                system.clone(),
                "agent",
                interaction_id,
                InteractionResult::None,
            )
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ResolveInteractionError::ResultVariantMismatch { .. }
        ));
        assert_eq!(store.interactions("agent").await.len(), 1);

        store
            .resolve_interaction(system, "agent", interaction_id, rejected("no"))
            .await
            .unwrap();
        assert!(matches!(
            response.await.unwrap(),
            InteractionResult::Approval {
                is_approved: false,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn resolve_accepts_question_results_only_for_question_interactions() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec(executed);
        let (interaction_id, response) = store
            .register_interaction(&system, "agent", language_question())
            .await;

        // 回答内容是否与问题一致由 question 工具的预检判断，这里只关心变体
        for invalid in [
            InteractionResult::Approval {
                is_approved: true,
                reject_reason: String::new(),
            },
            InteractionResult::None,
        ] {
            let error = store
                .resolve_interaction(system.clone(), "agent", interaction_id, invalid)
                .await
                .unwrap_err();
            assert!(matches!(
                error,
                ResolveInteractionError::ResultVariantMismatch { .. }
            ));
        }
        assert_eq!(store.interactions("agent").await.len(), 1);

        store
            .resolve_interaction(
                system,
                "agent",
                interaction_id,
                InteractionResult::Question {
                    answers: vec![answered(&[1], "用 Go")],
                },
            )
            .await
            .unwrap();
        assert!(matches!(
            response.await.unwrap(),
            InteractionResult::Question { answers }
                if answers.len() == 1 && answers[0].selected_options == [1]
        ));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn resolve_rejects_interactions_of_other_agents() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec(executed);
        let (interaction_id, _response) = store
            .register_interaction(&system, "agent", approval("run shell"))
            .await;

        let error = store
            .resolve_interaction(system, "other", interaction_id, approved(""))
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ResolveInteractionError::InteractionNotFound { .. }
        ));
        assert_eq!(store.interactions("agent").await.len(), 1);
    }

    #[tokio::test]
    async fn aborted_interactions_make_the_waiting_side_fail() {
        let system = system_with_topic("agent").await;
        let store = Arc::new(store_with_exec_and_interact(executed, approval_interact));
        let waiting = tokio::spawn({
            let store = store.clone();
            let system = system.clone();
            async move {
                store
                    .interaction(system, "agent", "panic_tool", &json!({}))
                    .await
            }
        });
        wait_for_pending_interaction(&store, "agent").await;

        store.abort_interactions().await;
        let result = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the interaction did not finish")
            .unwrap();
        assert!(matches!(
            result,
            Err(InteractionError::Aborted { agent_id }) if agent_id == "agent"
        ));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn interaction_survives_undeliverable_events_until_it_is_resolved() {
        // 没有事件 topic，NewInteraction 和 InteractionResolved 都无法送达。
        let system = system_with_agent("agent", false).await;
        let store = Arc::new(store_with_exec_and_interact(executed, approval_interact));
        let waiting = tokio::spawn({
            let store = store.clone();
            let system = system.clone();
            async move {
                store
                    .interaction(system, "agent", "panic_tool", &json!({}))
                    .await
            }
        });

        // 事件送不到时交互继续保留，等待方也继续等待，用户下一次打开页面时从快照里看到它。
        let interaction_id = wait_for_pending_interaction(&store, "agent").await;
        assert!(!waiting.is_finished());
        assert_eq!(store.interactions("agent").await.len(), 1);

        store
            .resolve_interaction(system, "agent", interaction_id, approved(""))
            .await
            .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the interaction did not finish")
            .unwrap()
            .unwrap();
        assert!(matches!(
            result,
            InteractionResult::Approval {
                is_approved: true,
                ..
            }
        ));
        assert!(store.interactions("agent").await.is_empty());
    }

    #[tokio::test]
    async fn preflight_falls_through_for_tools_without_preflight() {
        let system = system_with_topic("agent").await;
        let store = store_with_exec(executed);
        assert!(
            store
                .preflight(
                    system.clone(),
                    "agent",
                    "panic_tool",
                    &json!({}),
                    InteractionResult::None,
                )
                .unwrap()
                .is_none()
        );

        // 不存在的工具在预检阶段就被发现，不会交给 execute
        let Err(error) = store.preflight(
            system,
            "agent",
            "missing_tool",
            &json!({}),
            InteractionResult::None,
        ) else {
            panic!("an unknown tool must not pass preflight");
        };
        assert!(matches!(
            error,
            PreflightError::NoSuchTool { name } if name == "missing_tool"
        ));
    }

    #[tokio::test]
    async fn preflight_short_circuits_a_rejected_approval_without_executing_the_tool() {
        let system = system_with_topic("agent").await;
        let store = store_with_definition(executed, approval_interact, approval_preflight);

        let result = store
            .preflight(
                system.clone(),
                "agent",
                "panic_tool",
                &json!({ "title": "build" }),
                rejected("太危险"),
            )
            .expect("a rejected approval must not execute the tool")
            .expect("a rejected approval must produce a tool result");
        assert_eq!(result.text, "（工具被拒绝：panic_tool/build）\n太危险");
        assert!(result.media_list.is_empty());

        let result = store
            .preflight(
                system.clone(),
                "agent",
                "panic_tool",
                &json!({ "title": "  " }),
                rejected(""),
            )
            .expect("a rejected approval must not execute the tool")
            .expect("a rejected approval must produce a tool result");
        assert_eq!(result.text, "（工具被拒绝：panic_tool）");

        assert!(
            store
                .preflight(
                    system.clone(),
                    "agent",
                    "panic_tool",
                    &json!({}),
                    approved("fine"),
                )
                .unwrap()
                .is_none()
        );

        // 审批工具只接受审批结果，其它变体由预检报告
        let Err(error) = store.preflight(
            system,
            "agent",
            "panic_tool",
            &json!({}),
            InteractionResult::None,
        ) else {
            panic!("a mismatched interaction result must not pass preflight");
        };
        assert!(matches!(
            error,
            PreflightError::ResultVariantMismatch { name } if name == "panic_tool"
        ));
    }
}
