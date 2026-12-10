use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder, TransactionError,
};
use tokio_util::sync::CancellationToken;

use crate::{
    service::{
        agent_command_hub::AgentCommand,
        agent_event_hub::AgentEvent,
        persistence::entity,
        provider,
        provider_store::types::{Format, Preset},
        tool_store::{
            InteractionResult, QuestionAnswer, RawToolResult, ToolExecResult, ToolStoreExecuteError,
        },
    },
    system::System,
    types::{
        AbstractCotMessage, AbstractMessage, AbstractMessageType, AbstractOutputMessage,
        AbstractSystemMessage, AbstractToolCallMessage, AbstractUserMessage, ModelResponse,
        ModelResponseDelta, ModelResponseFinishReason, ModelResponseUsage,
    },
};

use super::{actor::*, command::*, inference::*, message::*, state::*, tool::*};

fn response(
    output: &str,
    cot: &str,
    tool_calls: Vec<AbstractToolCallMessage>,
    finish_reason: ModelResponseFinishReason,
) -> ModelResponse {
    ModelResponse {
        output: AbstractOutputMessage {
            text: output.to_owned(),
        },
        cot: AbstractCotMessage {
            text: cot.to_owned(),
        },
        tool_calls,
        finish_reason,
        usage: ModelResponseUsage {
            prompt_tokens: 1,
            completion_tokens: 1,
            cache_hit_tokens: None,
            cache_miss_tokens: None,
            reasoning_tokens: None,
        },
    }
}

fn tool_call(id: &str) -> AbstractToolCallMessage {
    AbstractToolCallMessage {
        id: id.to_owned(),
        name: "read_text".to_owned(),
        arguments: r#"{"path":"README.md"}"#.to_owned(),
    }
}

async fn system_with_agent(agent_id: &str) -> System {
    let system = System::new("sqlite::memory:").await.unwrap();
    let agent_id = agent_id.to_owned();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set(agent_id.clone()),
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
        .create_topic(agent_id.as_str())
        .await
        .unwrap();
    system
        .agent_command_hub()
        .create_queue(agent_id.as_str())
        .await
        .unwrap();
    system
}

fn shell_arguments(system: &System, long_running: bool) -> Option<String> {
    let definition = system
        .tool_store()
        .tool_specs()
        .into_iter()
        .find(|definition| definition.name == "shell")?;
    let shell = definition.parameters_schema["properties"]["shell"]["enum"][0]
        .as_str()?
        .to_owned();
    let command = match (shell.as_str(), long_running) {
        ("cmd", false) => "echo async-shell-result",
        ("cmd", true) => "ping -n 31 127.0.0.1 >nul",
        ("powershell" | "pwsh", false) => "Write-Output async-shell-result",
        ("powershell" | "pwsh", true) => "Start-Sleep -Seconds 30",
        (_, false) => "printf async-shell-result",
        (_, true) => "sleep 30",
    };
    Some(
        serde_json::json!({
            "shell": shell,
            "command": command,
            "is_async": true,
            "title": "test async shell"
        })
        .to_string(),
    )
}

async fn stored_agent(system: &System, agent_id: &str) -> entity::agent::Model {
    let agent_id = agent_id.to_owned();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::Entity::find_by_id(agent_id)
                .one(transaction)
                .await
        })
        .await
        .unwrap()
        .unwrap()
}

async fn stored_messages(system: &System, agent_id: &str) -> Vec<entity::agent_message::Model> {
    let agent_id = agent_id.to_owned();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::Entity::find()
                .filter(entity::agent_message::Column::AgentId.eq(agent_id))
                .order_by_asc(entity::agent_message::Column::Id)
                .all(transaction)
                .await
        })
        .await
        .unwrap()
}

async fn wait_for_actor_state(
    system: &System,
    agent_id: &str,
    expected: AgentActorState,
) -> entity::agent::Model {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let agent = stored_agent(system, agent_id).await;
            if agent.actor_state == expected.to_string() {
                break agent;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}

async fn push_command(system: &System, agent_id: &str, command: AgentCommand) {
    system
        .agent_command_hub()
        .push(agent_id, command)
        .await
        .unwrap();
}

/// 等待 shell 的审批交互登记完成并按给定决定结算，返回 interaction_id
async fn resolve_shell_approval(system: &System, agent_id: &str, is_approved: bool) -> i64 {
    let interaction_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Some(pending) = system.list_tool_interactions(agent_id).await.first() {
                break pending.interaction_id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the Shell approval interaction was never registered");
    system
        .resolve_tool_interaction(
            agent_id,
            interaction_id,
            InteractionResult::Approval {
                is_approved,
                reject_reason: if is_approved {
                    String::new()
                } else {
                    "too risky".to_owned()
                },
            },
        )
        .await
        .unwrap();
    interaction_id
}

fn successful_output_deltas(text: &str) -> Vec<ModelResponseDelta> {
    vec![
        ModelResponseDelta::Output(AbstractOutputMessage {
            text: text.to_owned(),
        }),
        ModelResponseDelta::Usage(ModelResponseUsage {
            prompt_tokens: 1,
            completion_tokens: 1,
            cache_hit_tokens: None,
            cache_miss_tokens: None,
            reasoning_tokens: None,
        }),
        ModelResponseDelta::Finish(ModelResponseFinishReason::Stop),
    ]
}

fn successful_stream_request(text: &str) -> provider::StreamRequest {
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    for delta in successful_output_deltas(text) {
        sender.try_send(delta).unwrap();
    }
    drop(sender);
    provider::stream_request_for_test(receiver)
}

/// 等待 question 的提问交互登记完成并以给定回答结算，返回 interaction_id
async fn resolve_question(system: &System, agent_id: &str, answers: Vec<QuestionAnswer>) -> i64 {
    let interaction_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Some(pending) = system.list_tool_interactions(agent_id).await.first() {
                break pending.interaction_id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the question interaction was never registered");
    system
        .resolve_tool_interaction(
            agent_id,
            interaction_id,
            InteractionResult::Question { answers },
        )
        .await
        .unwrap();
    interaction_id
}

async fn insert_tool_call(
    system: &System,
    agent_id: &str,
    tool_call_id: &str,
    tool_name: &str,
    arguments: &str,
) -> entity::agent_message::Model {
    let agent_id = agent_id.to_owned();
    let tool_call_id = tool_call_id.to_owned();
    let tool_name = tool_name.to_owned();
    let arguments = arguments.to_owned();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set(agent_id),
                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some(tool_call_id)),
                tool_name: Set(Some(tool_name)),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap()
}

async fn stored_tool_executions(system: &System) -> Vec<entity::tool_execution::Model> {
    system
        .persistence()
        .transaction(async |transaction| {
            entity::tool_execution::Entity::find()
                .all(transaction)
                .await
        })
        .await
        .unwrap()
}

async fn set_retry_policy(
    system: &System,
    agent_id: &str,
    network_error_retry: i64,
    server_error_retry: i64,
    malformed_output_retry: i64,
) {
    let agent_id = agent_id.to_owned();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set(agent_id),
                network_error_retry: Set(network_error_retry),
                server_error_retry: Set(server_error_retry),
                malformed_output_retry: Set(malformed_output_retry),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();
}

#[test]
fn validates_supported_model_response_shapes() {
    let output = validate_model_response(response(
        "answer",
        "reasoning",
        Vec::new(),
        ModelResponseFinishReason::Stop,
    ))
    .unwrap();
    assert!(matches!(
        output.as_slice(),
        [AbstractMessage::Cot(_), AbstractMessage::Output(_)]
    ));

    let mut invalid = response(
        "answer",
        "reasoning",
        Vec::new(),
        ModelResponseFinishReason::Stop,
    );
    invalid.usage.reasoning_tokens = Some(-1);
    assert!(validate_model_response(invalid).is_err());
    let mut invalid = response(
        "answer",
        "reasoning",
        Vec::new(),
        ModelResponseFinishReason::Stop,
    );
    invalid.usage.reasoning_tokens = Some(2);
    assert!(validate_model_response(invalid).is_err());

    let output = validate_model_response(response(
        "",
        "",
        vec![tool_call("call-1")],
        ModelResponseFinishReason::ToolCalls,
    ))
    .unwrap();
    assert!(matches!(output.as_slice(), [AbstractMessage::ToolCall(_)]));
}

#[test]
fn rejects_system_after_a_completed_output_turn() {
    let messages = vec![
        AbstractMessage::User(AbstractUserMessage {
            text: "question".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::Output(AbstractOutputMessage {
            text: "answer".to_owned(),
        }),
        AbstractMessage::System(AbstractSystemMessage {
            text: "late system".to_owned(),
        }),
    ];
    assert!(provider::validate_message_sequence(&messages).is_err());
}

#[test]
fn accepts_invalid_json_tool_arguments_for_tool_result_conversion() {
    let mut invalid_json = tool_call("call-1");
    invalid_json.arguments = "not json".to_owned();
    let output = validate_model_response(response(
        "",
        "",
        vec![invalid_json],
        ModelResponseFinishReason::ToolCalls,
    ))
    .unwrap();
    assert!(matches!(
        output.as_slice(),
        [AbstractMessage::ToolCall(tool_call)] if tool_call.arguments == "not json"
    ));
}

#[test]
fn rejects_invalid_tool_calls_and_finish_reasons() {
    let mut duplicate_ids = vec![tool_call("same"), tool_call("same")];
    duplicate_ids[1].name = "another_tool".to_owned();
    assert!(
        validate_model_response(response(
            "",
            "",
            duplicate_ids,
            ModelResponseFinishReason::ToolCalls,
        ))
        .is_err()
    );

    assert!(
        validate_model_response(response(
            "truncated",
            "",
            Vec::new(),
            ModelResponseFinishReason::Length,
        ))
        .is_err()
    );
    assert!(
        validate_model_response(response(
            "",
            "reasoning only",
            Vec::new(),
            ModelResponseFinishReason::Stop,
        ))
        .is_err()
    );
}

fn stored_message(
    id: i64,
    message_type: AbstractMessageType,
    call_id: &str,
) -> entity::agent_message::Model {
    entity::agent_message::Model {
        id,
        agent_id: "agent".to_owned(),

        message_type: message_type.to_string(),
        text: None,
        tool_call_id: Some(call_id.to_owned()),
        tool_name: None,
        tool_arguments: None,
        async_tool_execution_id: None,
        created_at: id,
    }
}

#[test]
fn selects_tool_calls_in_order_within_the_current_batch() {
    let messages = vec![
        stored_message(1, AbstractMessageType::ToolCall, "old"),
        stored_message(2, AbstractMessageType::ToolResult, "old"),
        stored_message(3, AbstractMessageType::ToolCall, "new-1"),
        stored_message(4, AbstractMessageType::ToolCall, "new-2"),
        stored_message(5, AbstractMessageType::ToolResult, "new-1"),
    ];
    let next = next_tool_call(&messages).unwrap().unwrap();
    assert_eq!(next.id, 4);

    let mut complete = messages;
    complete.push(stored_message(6, AbstractMessageType::ToolResult, "new-2"));
    assert!(next_tool_call(&complete).unwrap().is_none());
}

#[tokio::test]
async fn invalid_json_tool_arguments_become_a_matching_tool_result() {
    let system = system_with_agent("invalid-json").await;
    let command_queue = actor_command_queue(&system, "invalid-json").await.unwrap();
    let mut events = system
        .agent_event_hub()
        .subscribe("invalid-json")
        .await
        .unwrap();
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("invalid-json".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("call-invalid-json".to_owned())),
                tool_name: Set(Some("read_text".to_owned())),
                tool_arguments: Set(Some("not json".to_owned())),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();

    let state = execute_tool_call(&system, "invalid-json", &command_queue, tool_call)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state, AgentActorState::Running);

    let messages = stored_messages(&system, "invalid-json").await;
    assert_eq!(messages.len(), 2);
    let result = &messages[1];
    assert_eq!(
        result.message_type,
        AbstractMessageType::ToolResult.to_string()
    );
    assert_eq!(result.tool_call_id.as_deref(), Some("call-invalid-json"));
    assert!(
        result
            .text
            .as_deref()
            .unwrap()
            .starts_with("（工具执行失败：read_text）\n工具参数非法，必须是有效的 JSON：")
    );
    let AgentEvent::MessageAppended { message } = events.try_recv().unwrap() else {
        panic!("expected a message appended event");
    };
    assert_eq!(message.id, result.id);
    assert_eq!(message.tool_call_id.as_deref(), Some("call-invalid-json"));
}

#[tokio::test]
async fn unknown_tools_and_invalid_parameters_become_tool_errors_without_executing() {
    let system = system_with_agent("early-error").await;
    let command_queue = actor_command_queue(&system, "early-error").await.unwrap();
    for (tool_call_id, tool_name, arguments, expected) in [
        (
            "call-unknown",
            "missing_tool",
            "{}",
            "（工具执行失败：missing_tool）\n该工具不存在",
        ),
        (
            "call-invalid",
            "question",
            r#"{"questions":[]}"#,
            "（工具执行失败：question）\n参数 questions 非法，questions 至少包含一个问题",
        ),
    ] {
        let tool_call =
            insert_tool_call(&system, "early-error", tool_call_id, tool_name, arguments).await;
        let state = execute_tool_call(&system, "early-error", &command_queue, tool_call)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state, AgentActorState::Running);

        let messages = stored_messages(&system, "early-error").await;
        let result = messages.last().unwrap();
        assert_eq!(
            result.message_type,
            AbstractMessageType::ToolResult.to_string()
        );
        assert_eq!(result.tool_call_id.as_deref(), Some(tool_call_id));
        assert_eq!(result.text.as_deref(), Some(expected));
    }
    // 错误在交互阶段就已确定：工具不会被执行，也不会留下任何执行记录
    assert!(stored_tool_executions(&system).await.is_empty());
    assert!(
        system
            .list_tool_interactions("early-error")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn invalid_question_answers_become_a_tool_error_without_executing() {
    let system = system_with_agent("invalid-answer").await;
    let command_queue = actor_command_queue(&system, "invalid-answer")
        .await
        .unwrap();
    let arguments = serde_json::json!({
        "questions": [{
            "brief": "使用哪个语言？",
            "options": [{ "brief": "Rust" }, { "brief": "Go" }],
            "multiple": false
        }]
    })
    .to_string();
    let tool_call =
        insert_tool_call(&system, "invalid-answer", "call-1", "question", &arguments).await;
    let (result, _) = tokio::join!(
        execute_tool_call(&system, "invalid-answer", &command_queue, tool_call),
        resolve_question(
            &system,
            "invalid-answer",
            vec![QuestionAnswer {
                selected_options: vec![5],
                free_answer: String::new(),
            }],
        ),
    );
    assert_eq!(result.unwrap().unwrap(), AgentActorState::Running);

    let messages = stored_messages(&system, "invalid-answer").await;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].message_type, "ToolResult");
    assert_eq!(messages[1].tool_call_id.as_deref(), Some("call-1"));
    assert_eq!(
        messages[1].text.as_deref(),
        Some("（工具执行失败：question）\n第 1 个问题的选中项下标 5 超出候选范围")
    );
    // 错误在预检阶段就已确定：工具不会被执行，也不会留下任何执行记录
    assert!(stored_tool_executions(&system).await.is_empty());
    assert!(
        system
            .list_tool_interactions("invalid-answer")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn actor_without_work_releases_the_agent() {
    let system = system_with_agent("idle").await;
    let mut events = system.agent_event_hub().subscribe("idle").await.unwrap();
    run_agent_actor(system.clone(), "idle".to_owned())
        .await
        .unwrap();

    let agent = stored_agent(&system, "idle").await;
    assert!(!agent.actor_running);
    assert_eq!(agent.actor_state, AgentActorState::NoActor.to_string());
    assert_eq!(agent.error, None);
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn final_output_is_published_once_after_a_natural_output_finish() {
    let system = system_with_agent("final-output").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("final-output".to_owned()),
                message_type: Set(AbstractMessageType::Output.to_string()),
                text: Set(Some("finished".to_owned())),
                tool_call_id: Set(None),
                tool_name: Set(None),
                tool_arguments: Set(None),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let mut events = system
        .agent_event_hub()
        .subscribe("final-output")
        .await
        .unwrap();

    run_agent_actor(system.clone(), "final-output".to_owned())
        .await
        .unwrap();
    assert!(matches!(events.try_recv(), Ok(AgentEvent::FinalOutput)));
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn fatal_actor_error_requests_immediate_shutdown_without_cleaning_up_system() {
    let system = system_with_agent("fatal").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("fatal".to_owned()),
                actor_state: Set(AgentActorState::NoActor.to_string()),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();
    spawn_agent_actor(system.clone(), "fatal".to_owned()).unwrap();

    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        system.wait_for_immediate_shutdown_signal(),
    )
    .await
    .unwrap();
    // Actor 只发出请求；入口协调者完成外围收尾前不会清理 System。
    assert!(!system.list_available_providers().is_empty());
    assert_eq!(stored_agent(&system, "fatal").await.id, "fatal");

    system.shutdown().await;
}

#[tokio::test]
async fn moves_an_inbox_batch_and_its_media_atomically() {
    let system = system_with_agent("inbox").await;
    system
        .persistence()
        .transaction(async |transaction| {
            let specifications = [
                (AbstractMessageType::User, "user-1"),
                (AbstractMessageType::System, "system-1"),
                (AbstractMessageType::User, "user-2"),
                (AbstractMessageType::System, "system-2"),
            ];
            let mut first_user_id = None;
            for (created_at, (message_type, text)) in specifications.into_iter().enumerate() {
                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("inbox".to_owned()),

                    cut_in: Set(false),
                    message_type: Set(message_type.to_string()),
                    text: Set(Some(text.to_owned())),
                    async_tool_execution_id: Set(None),
                    created_at: Set(created_at as i64),
                }
                .insert(transaction)
                .await?;
                if message_type == AbstractMessageType::User && first_user_id.is_none() {
                    first_user_id = Some(inbox.id);
                }
            }
            entity::agent_inbox_media::ActiveModel {
                id: Set("media".to_owned()),
                inbox_id: Set(first_user_id.unwrap()),
                position: Set(0),
                mime: Set("image/webp".to_owned()),
                blob: Set(vec![1, 2, 3]),
                preview_blob: Set(Some(vec![4, 5, 6])),
            }
            .insert(transaction)
            .await?;
            Ok(())
        })
        .await
        .map_err(|error| match error {
            TransactionError::Connection(error) | TransactionError::Transaction(error) => error,
        })
        .unwrap();

    assert!(
        move_inbox_if_user_exists(&system, "inbox", InboxMovePolicy::AnyUser)
            .await
            .unwrap()
    );
    let messages = stored_messages(&system, "inbox").await;
    let summary: Vec<_> = messages
        .iter()
        .map(|message| {
            (
                message_type(message).unwrap().to_string(),
                message.text.clone().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("System".to_owned(), "system-1".to_owned()),
            ("System".to_owned(), "system-2".to_owned()),
            ("User".to_owned(), "user-1".to_owned()),
            ("User".to_owned(), "user-2".to_owned()),
        ]
    );

    let user_message_id = messages[2].id;
    let (remaining_inbox, media) = system
        .persistence()
        .transaction(async |transaction| {
            let remaining_inbox = entity::agent_inbox::Entity::find().all(transaction).await?;
            let media = entity::agent_message_media::Entity::find()
                .filter(entity::agent_message_media::Column::MessageId.eq(user_message_id))
                .all(transaction)
                .await?;
            Ok((remaining_inbox, media))
        })
        .await
        .map_err(|error| match error {
            TransactionError::Connection(error) | TransactionError::Transaction(error) => error,
        })
        .unwrap();
    assert!(remaining_inbox.is_empty());
    assert_eq!(media.len(), 1);
    assert_eq!(media[0].blob, vec![1, 2, 3]);
    assert_eq!(media[0].preview_blob, Some(vec![4, 5, 6]));
}

#[tokio::test]
async fn cut_in_policy_ignores_regular_users_then_moves_the_whole_ordered_batch() {
    let system = system_with_agent("cut-in-policy").await;
    system
        .message_agent(
            "cut-in-policy",
            AbstractUserMessage {
                text: "regular".to_owned(),
                media_list: Vec::new(),
            },
            Vec::new(),
        )
        .await
        .unwrap();
    let (regular, passive) = system
        .persistence()
        .transaction(async |transaction| {
            let regular = entity::agent_inbox::Entity::find()
                .one(transaction)
                .await?
                .unwrap();
            let passive = entity::agent_inbox::ActiveModel {
                id: NotSet,
                agent_id: Set("cut-in-policy".to_owned()),

                cut_in: Set(false),
                message_type: Set(AbstractMessageType::System.to_string()),
                text: Set(Some("passive".to_owned())),
                async_tool_execution_id: Set(None),
                created_at: Set(1),
            }
            .insert(transaction)
            .await?;
            Ok::<_, sea_orm::DbErr>((regular, passive))
        })
        .await
        .unwrap();

    assert!(
        !move_inbox_if_user_exists(&system, "cut-in-policy", InboxMovePolicy::CutInUser,)
            .await
            .unwrap()
    );
    system.user_message_cut_in(regular.id).await.unwrap();
    assert!(
        move_inbox_if_user_exists(&system, "cut-in-policy", InboxMovePolicy::CutInUser,)
            .await
            .unwrap()
    );

    let messages = stored_messages(&system, "cut-in-policy").await;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].text.as_deref(), Some("passive"));
    assert_eq!(messages[0].created_at, passive.created_at);
    assert_eq!(messages[0].message_type, "System");
    assert_eq!(messages[1].text.as_deref(), Some("（真实用户）\nregular"));
    assert_eq!(messages[1].message_type, "User");
}

#[tokio::test]
async fn tool_result_waits_for_regular_user_but_admits_cut_in_user() {
    for (agent_id, cut_in) in [("regular-after-tool", false), ("cut-in-after-tool", true)] {
        let system = system_with_agent(agent_id).await;
        system
            .persistence()
            .transaction(async |transaction| {
                for (message_type, call_id) in [
                    (AbstractMessageType::ToolCall, "call"),
                    (AbstractMessageType::ToolResult, "call"),
                ] {
                    entity::agent_message::ActiveModel {
                        id: NotSet,
                        agent_id: Set(agent_id.to_owned()),

                        message_type: Set(message_type.to_string()),
                        text: Set(Some("result".to_owned())),
                        tool_call_id: Set(Some(call_id.to_owned())),
                        tool_name: Set((message_type == AbstractMessageType::ToolCall)
                            .then_some("unused".to_owned())),
                        tool_arguments: Set((message_type == AbstractMessageType::ToolCall)
                            .then_some("{}".to_owned())),
                        async_tool_execution_id: Set(None),
                        created_at: Set(0),
                    }
                    .insert(transaction)
                    .await?;
                }
                Ok::<_, sea_orm::DbErr>(())
            })
            .await
            .unwrap();
        system
            .message_agent(
                agent_id,
                AbstractUserMessage {
                    text: "queued".to_owned(),
                    media_list: Vec::new(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        let inbox_id = system
            .persistence()
            .transaction(async |transaction| {
                Ok::<_, sea_orm::DbErr>(
                    entity::agent_inbox::Entity::find()
                        .one(transaction)
                        .await?
                        .unwrap()
                        .id,
                )
            })
            .await
            .unwrap();
        if cut_in {
            system.user_message_cut_in(inbox_id).await.unwrap();
        }

        run_agent_actor(system.clone(), agent_id.to_owned())
            .await
            .unwrap();
        let agent = stored_agent(&system, agent_id).await;
        assert!(!agent.actor_running);
        assert!(agent.error.unwrap().contains("unknown provider"));
        let messages = stored_messages(&system, agent_id).await;
        assert_eq!(messages.len(), if cut_in { 3 } else { 2 });
        let remaining_inbox = system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::Entity::find().all(transaction).await
            })
            .await
            .unwrap();
        assert_eq!(remaining_inbox.len(), if cut_in { 0 } else { 1 });
        if cut_in {
            assert_eq!(messages[2].message_type, "User");
        }
    }
}

#[tokio::test]
async fn final_actor_check_ignores_system_inbox() {
    let passive = system_with_agent("passive-system").await;
    passive
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox::ActiveModel {
                id: NotSet,
                agent_id: Set("passive-system".to_owned()),
                cut_in: Set(false),
                message_type: Set(AbstractMessageType::System.to_string()),
                text: Set(Some("passive".to_owned())),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    assert!(
        finish_actor_if_inbox_empty(&passive, "passive-system", false)
            .await
            .unwrap()
    );
    assert_eq!(
        stored_agent(&passive, "passive-system").await.actor_state,
        AgentActorState::NoActor.to_string()
    );
}

#[tokio::test]
async fn claims_and_executes_a_tool_before_storing_its_result() {
    use std::io::Write as _;

    let system = system_with_agent("tool").await;
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "hello from tool").unwrap();
    let arguments = serde_json::json!({
        "path": file.path().to_string_lossy()
    })
    .to_string();
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("tool".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("call-1".to_owned())),
                tool_name: Set(Some("read_text".to_owned())),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();

    let command_queue = actor_command_queue(&system, "tool").await.unwrap();
    execute_tool_call(&system, "tool", &command_queue, tool_call.clone())
        .await
        .unwrap()
        .unwrap();
    let messages = stored_messages(&system, "tool").await;
    assert_eq!(messages.len(), 2);
    assert!(matches!(
        message_type(&messages[1]),
        Some(AbstractMessageType::ToolResult)
    ));
    assert_eq!(messages[1].tool_call_id.as_deref(), Some("call-1"));
    assert!(
        messages[1]
            .text
            .as_deref()
            .unwrap()
            .contains("hello from tool")
    );
    assert!(matches!(
        claim_tool_execution(&system, "tool", tool_call.id)
            .await
            .unwrap(),
        ToolExecutionClaim::AlreadyExists
    ));
}

#[tokio::test]
async fn async_shell_returns_receipt_then_delivers_final_result() {
    let system = system_with_agent("async-tool").await;
    let Some(arguments) = shell_arguments(&system, false) else {
        return;
    };
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("async-tool".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("async-call".to_owned())),
                tool_name: Set(Some("shell".to_owned())),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let mut events = system
        .agent_event_hub()
        .subscribe("async-tool")
        .await
        .unwrap();
    let command_queue = actor_command_queue(&system, "async-tool").await.unwrap();
    let (result, _) = tokio::join!(
        execute_tool_call(&system, "async-tool", &command_queue, tool_call),
        resolve_shell_approval(&system, "async-tool", true),
    );
    result.unwrap().unwrap();

    let messages = stored_messages(&system, "async-tool").await;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].message_type, "ToolResult");
    assert_eq!(
        messages[1].text.as_deref(),
        Some("工具已开始执行，执行结果将在未来以 user 消息的形式返回给你")
    );
    assert_eq!(messages[1].async_tool_execution_id, None);
    let execution = system
        .persistence()
        .transaction(async |transaction| {
            entity::async_tool_execution::Entity::find()
                .one(transaction)
                .await
        })
        .await
        .unwrap()
        .unwrap();
    let snapshot = system.get_agent_snapshot("async-tool").await.unwrap();
    if !snapshot.async_tool_calls.is_empty() {
        assert_eq!(
            snapshot.async_tool_calls[0].async_tool_execution_id,
            execution.id
        );
    }

    let inbox = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let inbox = system
                .persistence()
                .transaction(async |transaction| {
                    entity::agent_inbox::Entity::find()
                        .filter(
                            entity::agent_inbox::Column::AsyncToolExecutionId
                                .eq(execution.id.as_str()),
                        )
                        .one(transaction)
                        .await
                })
                .await
                .unwrap();
            if let Some(inbox) = inbox {
                break inbox;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(inbox.message_type, "User");

    assert!(inbox.cut_in);
    assert!(inbox.text.unwrap().contains("async-shell-result"));

    let mut started = false;
    let mut finished = false;
    while let Ok(event) = events.try_recv() {
        match event {
            AgentEvent::AsyncToolExecStarted { async_tool_info } => {
                assert_eq!(async_tool_info.async_tool_execution_id, execution.id);
                started = true;
            }
            AgentEvent::AsyncToolExecFinished {
                async_tool_execution_id,
            } => {
                assert_eq!(async_tool_execution_id, execution.id);
                finished = true;
            }
            _ => {}
        }
    }
    assert!(started);
    assert!(finished);
    assert!(
        system
            .async_tool_supervisor()
            .get_async_tool_executions("async-tool")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn rejected_shell_approval_persists_the_rejected_result_without_executing() {
    let system = system_with_agent("reject-shell").await;
    let Some(arguments) = shell_arguments(&system, false) else {
        return;
    };
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("reject-shell".to_owned()),
                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("reject-call".to_owned())),
                tool_name: Set(Some("shell".to_owned())),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let mut events = system
        .agent_event_hub()
        .subscribe("reject-shell")
        .await
        .unwrap();
    let command_queue = actor_command_queue(&system, "reject-shell").await.unwrap();
    let (result, interaction_id) = tokio::join!(
        execute_tool_call(&system, "reject-shell", &command_queue, tool_call.clone()),
        resolve_shell_approval(&system, "reject-shell", false),
    );
    assert_eq!(result.unwrap().unwrap(), AgentActorState::Running);

    let messages = stored_messages(&system, "reject-shell").await;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].message_type, "ToolResult");
    assert_eq!(messages[1].tool_call_id.as_deref(), Some("reject-call"));
    assert_eq!(
        messages[1].text.as_deref(),
        Some("（工具被拒绝：shell/test async shell）\ntoo risky")
    );
    // 被拒绝的工具不会被执行，也不会留下任何执行记录
    let (tool_executions, async_executions) = system
        .persistence()
        .transaction(async |transaction| {
            Ok::<_, sea_orm::DbErr>((
                entity::tool_execution::Entity::find()
                    .all(transaction)
                    .await?,
                entity::async_tool_execution::Entity::find()
                    .all(transaction)
                    .await?,
            ))
        })
        .await
        .unwrap();
    assert!(tool_executions.is_empty());
    assert!(async_executions.is_empty());
    assert!(
        system
            .list_tool_interactions("reject-shell")
            .await
            .is_empty()
    );
    assert!(matches!(
        claim_tool_execution(&system, "reject-shell", tool_call.id)
            .await
            .unwrap(),
        ToolExecutionClaim::Claimed { .. }
    ));

    let mut new_interaction = false;
    let mut resolved = false;
    let mut appended = false;
    while let Ok(event) = events.try_recv() {
        match event {
            AgentEvent::NewInteraction { interaction } => {
                assert_eq!(interaction.interaction_id, interaction_id);
                new_interaction = true;
            }
            AgentEvent::InteractionResolved { interaction_id: id } => {
                assert_eq!(id, interaction_id);
                resolved = true;
            }
            AgentEvent::MessageAppended { message } => {
                assert_eq!(message.id, messages[1].id);
                appended = true;
            }
            _ => {}
        }
    }
    assert!(new_interaction);
    assert!(resolved);
    assert!(appended);
}

#[tokio::test]
async fn async_shell_can_be_cancelled_by_user() {
    let system = system_with_agent("cancel-async-tool").await;
    let Some(arguments) = shell_arguments(&system, true) else {
        return;
    };
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("cancel-async-tool".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("cancel-async-call".to_owned())),
                tool_name: Set(Some("shell".to_owned())),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let command_queue = actor_command_queue(&system, "cancel-async-tool")
        .await
        .unwrap();
    let (result, _) = tokio::join!(
        execute_tool_call(&system, "cancel-async-tool", &command_queue, tool_call),
        resolve_shell_approval(&system, "cancel-async-tool", true),
    );
    result.unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let snapshot = system
        .get_agent_snapshot("cancel-async-tool")
        .await
        .unwrap();
    assert_eq!(snapshot.async_tool_calls.len(), 1);
    let id = snapshot.async_tool_calls[0].async_tool_execution_id.clone();

    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        system.cancel_async_tool_execution("cancel-async-tool", &id),
    )
    .await
    .expect("async Shell cancellation timed out")
    .unwrap();
    let inbox = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox::Entity::find()
                .filter(entity::agent_inbox::Column::AsyncToolExecutionId.eq(id))
                .one(transaction)
                .await
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inbox.message_type, "User");

    assert!(inbox.cut_in);
    assert_eq!(
        inbox.text.as_deref(),
        Some("（异步工具）\n（工具被取消：shell/test async shell）")
    );
    assert!(
        system
            .get_agent_snapshot("cancel-async-tool")
            .await
            .unwrap()
            .async_tool_calls
            .is_empty()
    );
}

#[tokio::test]
async fn async_shell_shutdown_defers_result_to_recovery() {
    let system = system_with_agent("shutdown-async-tool").await;
    let Some(arguments) = shell_arguments(&system, true) else {
        return;
    };
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("shutdown-async-tool".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("shutdown-async-call".to_owned())),
                tool_name: Set(Some("shell".to_owned())),
                tool_arguments: Set(Some(arguments)),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let command_queue = actor_command_queue(&system, "shutdown-async-tool")
        .await
        .unwrap();
    let (result, _) = tokio::join!(
        execute_tool_call(&system, "shutdown-async-tool", &command_queue, tool_call),
        resolve_shell_approval(&system, "shutdown-async-tool", true),
    );
    result.unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        system.async_tool_supervisor().shutdown(),
    )
    .await
    .expect("async tool shutdown timed out");
    assert!(
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent_inbox::Entity::find().all(transaction).await
            })
            .await
            .unwrap()
            .is_empty()
    );
    let snapshot = system
        .get_agent_snapshot("shutdown-async-tool")
        .await
        .unwrap();
    assert_eq!(snapshot.async_tool_calls.len(), 1);

    system.async_tool_supervisor().recover().await.unwrap();
    let inbox = system
        .persistence()
        .transaction(async |transaction| entity::agent_inbox::Entity::find().one(transaction).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inbox.message_type, "User");

    assert!(inbox.cut_in);
    assert!(inbox.text.unwrap().contains("异常、被中断"));
    assert!(
        system
            .get_agent_snapshot("shutdown-async-tool")
            .await
            .unwrap()
            .async_tool_calls
            .is_empty()
    );
}

#[tokio::test]
async fn recovery_delivers_interrupted_async_result_and_preserves_its_id() {
    let system = system_with_agent("recover-async-tool").await;
    let tool_call = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("recover-async-tool".to_owned()),

                message_type: Set(AbstractMessageType::ToolCall.to_string()),
                text: Set(None),
                tool_call_id: Set(Some("recover-async-call".to_owned())),
                tool_name: Set(Some("shell".to_owned())),
                tool_arguments: Set(Some("{\"shell\":\"sh\",\"title\":\"recover\"}".to_owned())),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();
    let ToolExecutionClaim::Claimed { tool_execution_id } =
        claim_tool_execution(&system, "recover-async-tool", tool_call.id)
            .await
            .unwrap()
    else {
        panic!("new tool execution must be claimed");
    };
    let async_id = uuid::Uuid::new_v4().to_string();
    system
        .persistence()
        .transaction(async |transaction| {
            entity::async_tool_execution::ActiveModel {
                id: Set(async_id.clone()),
                tool_execution_id: Set(tool_execution_id),
                agent_id: Set("recover-async-tool".to_owned()),
            }
            .insert(transaction)
            .await
        })
        .await
        .unwrap();

    system.async_tool_supervisor().recover().await.unwrap();
    let inbox = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox::Entity::find()
                .filter(entity::agent_inbox::Column::AsyncToolExecutionId.eq(&async_id))
                .one(transaction)
                .await
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(inbox.message_type, "User");

    assert!(inbox.cut_in);
    let text = inbox.text.unwrap();
    assert!(text.contains("异常、被中断"));
    assert!(text.contains("shell"));
    assert!(text.starts_with("（异步工具）\n（工具执行失败：shell/recover）\n"));
    assert!(
        move_inbox_if_user_exists(&system, "recover-async-tool", InboxMovePolicy::AnyUser,)
            .await
            .unwrap()
    );
    let messages = stored_messages(&system, "recover-async-tool").await;
    let result = messages.last().unwrap();
    assert_eq!(result.message_type, "User");

    assert_eq!(
        result.async_tool_execution_id.as_deref(),
        Some(async_id.as_str())
    );
    assert!(
        system
            .async_tool_supervisor()
            .get_async_tool_executions("recover-async-tool")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn message_agent_spawns_actor_and_releases_it_after_request_failure() {
    let system = system_with_agent("message").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("message".to_owned()),
                actor_running: Set(false),
                actor_state: Set(AgentActorState::NoActor.to_string()),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();
    let mut agent_events = system.agent_event_hub().subscribe("message").await.unwrap();

    system
        .message_agent(
            "message",
            AbstractUserMessage {
                text: "hello".to_owned(),
                media_list: Vec::new(),
            },
            Vec::new(),
        )
        .await
        .unwrap();

    let terminal_agent = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let agent = stored_agent(&system, "message").await;
            if !agent.actor_running {
                break agent;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(terminal_agent.error.unwrap().contains("unknown provider"));

    let messages = stored_messages(&system, "message").await;
    assert_eq!(messages.len(), 1);
    assert!(matches!(
        message_type(&messages[0]),
        Some(AbstractMessageType::User)
    ));

    let mut inference_started = false;
    let mut inference_finished = false;
    let mut inbox_removed = false;
    let mut message_appended = false;
    while let Ok(event) = agent_events.try_recv() {
        match event {
            AgentEvent::InferenceStarted => inference_started = true,
            AgentEvent::InferenceFinished { is_error } => {
                assert!(is_error);
                inference_finished = true;
            }
            AgentEvent::InboxRemoved { .. } => inbox_removed = true,
            AgentEvent::MessageAppended { .. } => message_appended = true,
            _ => {}
        }
    }
    assert!(inbox_removed);
    assert!(message_appended);
    assert!(inference_started);
    assert!(inference_finished);
}

#[test]
fn classifies_provider_errors_for_retry() {
    use provider::CreateStreamRequestError as Error;

    let cases = vec![
        (Error::RequestTimeout, Some(RetryKind::Network)),
        (
            Error::ConnectionError {
                url: "https://example.com".to_owned(),
            },
            Some(RetryKind::Network),
        ),
        (
            Error::HttpStatusError {
                status_code: 429,
                body: "busy".to_owned(),
            },
            Some(RetryKind::Server),
        ),
        (
            Error::HttpStatusError {
                status_code: 503,
                body: "unavailable".to_owned(),
            },
            Some(RetryKind::Server),
        ),
        (
            Error::InvalidResponse {
                message: "bad chunk".to_owned(),
            },
            Some(RetryKind::MalformedOutput),
        ),
        (Error::InvalidApiKey, None),
        (
            Error::HttpStatusError {
                status_code: 400,
                body: "bad request".to_owned(),
            },
            None,
        ),
    ];

    for (error, expected) in cases {
        assert_eq!(
            InferenceError::from_create_error(error).retry_kind(),
            expected
        );
    }
}

#[test]
fn classifies_network_and_resource_finish_reasons_by_their_actual_category() {
    assert_eq!(
        retryable_finish_reason_error(&ModelResponseFinishReason::NetworkError)
            .unwrap()
            .retry_kind(),
        Some(RetryKind::Network)
    );
    assert_eq!(
        retryable_finish_reason_error(&ModelResponseFinishReason::InsufficientSystemResource)
            .unwrap()
            .retry_kind(),
        Some(RetryKind::Server)
    );
    assert!(retryable_finish_reason_error(&ModelResponseFinishReason::Stop).is_none());
    assert!(retryable_finish_reason_error(&ModelResponseFinishReason::Length).is_none());
}

#[test]
fn retry_tracker_applies_finite_zero_and_infinite_limits_per_category() {
    let policy = RetryPolicy {
        network_error_retry: 2,
        server_error_retry: -1,
        malformed_output_retry: 0,
    };
    let mut tracker = RetryTracker::default();

    assert_eq!(tracker.next_retry(RetryKind::Network, policy), Some(1));
    assert_eq!(tracker.next_retry(RetryKind::Network, policy), Some(2));
    assert_eq!(tracker.next_retry(RetryKind::Network, policy), None);
    assert_eq!(tracker.next_retry(RetryKind::MalformedOutput, policy), None);
    for expected in 1..=100 {
        assert_eq!(
            tracker.next_retry(RetryKind::Server, policy),
            Some(expected)
        );
    }
}

#[tokio::test]
async fn retries_each_error_category_and_persists_only_the_successful_attempt() {
    let system = system_with_agent("retry-success").await;
    set_retry_policy(&system, "retry-success", 1, 1, 1).await;
    let command_queue = actor_command_queue(&system, "retry-success").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "retry-success")
        .await
        .unwrap();
    let mut events = system
        .agent_event_hub()
        .subscribe("retry-success")
        .await
        .unwrap();
    let mut attempts = 0;

    let state = run_inference_with_retry(
        &system,
        "retry-success",
        &command_queue,
        agent,
        messages,
        |_, _| {
            attempts += 1;
            let result = match attempts {
                1 => Err(InferenceError::from_create_error(
                    provider::CreateStreamRequestError::RequestTimeout,
                )),
                2 => Err(InferenceError::from_create_error(
                    provider::CreateStreamRequestError::HttpStatusError {
                        status_code: 503,
                        body: "unavailable".to_owned(),
                    },
                )),
                3 => Ok(provider::stream_request_with_results_for_test(vec![
                    Ok(ModelResponseDelta::Output(AbstractOutputMessage {
                        text: "must not be persisted".to_owned(),
                    })),
                    Ok(ModelResponseDelta::Usage(ModelResponseUsage {
                        prompt_tokens: 1,
                        completion_tokens: 1,
                        cache_hit_tokens: None,
                        cache_miss_tokens: None,
                        reasoning_tokens: None,
                    })),
                    Ok(ModelResponseDelta::Finish(
                        ModelResponseFinishReason::Length,
                    )),
                ])),
                4 => Ok(successful_stream_request("after retries")),
                _ => unreachable!("unexpected attempt"),
            };
            async move { result }
        },
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(state, AgentActorState::Running);
    assert_eq!(attempts, 4);
    let messages = stored_messages(&system, "retry-success").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text.as_deref(), Some("after retries"));
    let agent = stored_agent(&system, "retry-success").await;
    assert_eq!(agent.context_size, 2);
    assert!(agent.last_inference_request_time.is_some());
    assert_eq!(agent.last_cache_heartbeat_time, None);

    let mut started = 0;
    let mut finished = Vec::new();
    while let Ok(event) = events.try_recv() {
        match event {
            AgentEvent::InferenceStarted => started += 1,
            AgentEvent::InferenceFinished { is_error } => finished.push(is_error),
            _ => {}
        }
    }
    assert_eq!(started, 4);
    assert_eq!(finished, [true, true, true, false]);
}

#[tokio::test]
async fn successful_inference_records_tps_and_cache_hit_rate() {
    let system = system_with_agent("usage-stats").await;
    let command_queue = actor_command_queue(&system, "usage-stats").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "usage-stats").await.unwrap();
    let mut server_events = system.server_event_hub().subscribe();

    let state = run_inference_with_retry(
        &system,
        "usage-stats",
        &command_queue,
        agent,
        messages,
        |_, _| async {
            Ok(provider::stream_request_with_results_for_test(vec![
                Ok(ModelResponseDelta::Output(AbstractOutputMessage {
                    text: "stats".to_owned(),
                })),
                Ok(ModelResponseDelta::Usage(ModelResponseUsage {
                    prompt_tokens: 100,
                    completion_tokens: 10,
                    cache_hit_tokens: Some(80),
                    cache_miss_tokens: Some(20),
                    reasoning_tokens: Some(4),
                })),
                Ok(ModelResponseDelta::Finish(ModelResponseFinishReason::Stop)),
            ]))
        },
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(state, AgentActorState::Running);
    let agent = stored_agent(&system, "usage-stats").await;
    assert_eq!(agent.context_size, 110);
    assert!(agent.latest_tps > 0);
    assert_eq!(agent.latest_cache_hit_rate, 0.8);
    let usage = system
        .persistence()
        .transaction(async |transaction| {
            entity::usage_statistics::Entity::find()
                .all(transaction)
                .await
        })
        .await
        .unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].provider_id, "unused");
    assert_eq!(usage[0].model_id, "unused");
    assert_eq!(usage[0].prompt_tokens, Some(100));
    assert_eq!(usage[0].cache_hit_tokens, Some(80));
    assert_eq!(usage[0].cache_miss_tokens, Some(20));
    assert_eq!(usage[0].completion_tokens, Some(10));
    assert_eq!(usage[0].reasoning_tokens, Some(4));
    assert_eq!(usage[0].output_tokens, Some(6));

    let mut latest_update = None;
    while let Ok(event) = server_events.try_recv() {
        if let crate::service::server_event_hub::ServerEvent::AgentUpdate { agent } = event
            && agent.id == "usage-stats"
        {
            latest_update = Some(agent);
        }
    }
    let latest_update = latest_update.expect("the persisted usage should be published");
    assert!(latest_update.latest_tps > 0);
    assert_eq!(latest_update.latest_cache_hit_rate, 0.8);
}

#[tokio::test]
async fn retry_limit_counts_retries_after_the_initial_attempt() {
    let system = system_with_agent("retry-limit").await;
    set_retry_policy(&system, "retry-limit", 2, 0, 0).await;
    let command_queue = actor_command_queue(&system, "retry-limit").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "retry-limit").await.unwrap();
    let mut attempts = 0;

    let error = run_inference_with_retry(
        &system,
        "retry-limit",
        &command_queue,
        agent,
        messages,
        |_, _| {
            attempts += 1;
            async move {
                Err(InferenceError::from_create_error(
                    provider::CreateStreamRequestError::RequestTimeout,
                ))
            }
        },
    )
    .await
    .unwrap()
    .unwrap_err();

    assert!(error.contains("request timeout"));
    assert_eq!(attempts, 3);
    assert!(stored_messages(&system, "retry-limit").await.is_empty());
    let agent = stored_agent(&system, "retry-limit").await;
    assert_eq!(agent.context_size, 0);
    assert!(agent.last_inference_request_time.is_some());
}

#[tokio::test]
async fn invalid_api_key_is_not_retried() {
    let system = system_with_agent("retry-key").await;
    set_retry_policy(&system, "retry-key", -1, -1, -1).await;
    let command_queue = actor_command_queue(&system, "retry-key").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "retry-key").await.unwrap();
    let mut attempts = 0;

    let error = run_inference_with_retry(
        &system,
        "retry-key",
        &command_queue,
        agent,
        messages,
        |_, _| {
            attempts += 1;
            async move {
                Err(InferenceError::from_create_error(
                    provider::CreateStreamRequestError::InvalidApiKey,
                ))
            }
        },
    )
    .await
    .unwrap()
    .unwrap_err();

    assert!(error.contains("invalid api key"));
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn pause_command_is_applied_between_retry_attempts() {
    let system = system_with_agent("retry-pause").await;
    set_retry_policy(&system, "retry-pause", -1, 0, 0).await;
    let command_queue = actor_command_queue(&system, "retry-pause").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "retry-pause").await.unwrap();
    push_command(&system, "retry-pause", AgentCommand::Pause).await;
    let mut attempts = 0;

    let state = run_inference_with_retry(
        &system,
        "retry-pause",
        &command_queue,
        agent,
        messages,
        |_, _| {
            attempts += 1;
            async move {
                Err(InferenceError::from_create_error(
                    provider::CreateStreamRequestError::ConnectionError {
                        url: "https://example.com".to_owned(),
                    },
                ))
            }
        },
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(state, AgentActorState::Paused);
    assert_eq!(attempts, 1);
    assert_eq!(
        stored_agent(&system, "retry-pause").await.actor_state,
        AgentActorState::Paused.to_string()
    );
}

#[tokio::test]
async fn pausing_attempt_failure_finishes_pause_instead_of_retrying() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let system = system_with_agent("retry-pausing").await;
    set_retry_policy(&system, "retry-pausing", 1, 0, 0).await;
    let command_queue = actor_command_queue(&system, "retry-pausing").await.unwrap();
    let (agent, messages) = load_inference_input(&system, "retry-pausing")
        .await
        .unwrap();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let request = provider::fallible_stream_request_for_test(receiver);
    let attempts = Arc::new(AtomicUsize::new(0));
    let task_attempts = attempts.clone();
    let task_system = system.clone();
    let task_queue = command_queue.clone();
    let task = tokio::spawn(async move {
        let mut request = Some(request);
        run_inference_with_retry(
            &task_system,
            "retry-pausing",
            &task_queue,
            agent,
            messages,
            move |_, _| {
                task_attempts.fetch_add(1, Ordering::Relaxed);
                let result = match request.take() {
                    Some(request) => Ok(request),
                    None => Err(InferenceError::from_create_error(
                        provider::CreateStreamRequestError::RequestTimeout,
                    )),
                };
                async move { result }
            },
        )
        .await
    });

    push_command(&system, "retry-pausing", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "retry-pausing", AgentActorState::Pausing).await;
    sender
        .send(Err(provider::CreateStreamRequestError::ConnectionError {
            url: "https://example.com".to_owned(),
        }))
        .await
        .unwrap();
    drop(sender);

    assert_eq!(
        task.await.unwrap().unwrap().unwrap(),
        AgentActorState::Paused
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 1);
    assert_eq!(
        stored_agent(&system, "retry-pausing").await.actor_state,
        AgentActorState::Paused.to_string()
    );
    assert!(stored_messages(&system, "retry-pausing").await.is_empty());
}

#[test]
fn operation_commands_can_pause_resume_and_stop() {
    assert_eq!(
        reduce_operation_command(AgentActorState::Running, AgentCommand::Pause),
        OperationCommandAction::Continue(AgentActorState::Pausing)
    );
    assert_eq!(
        reduce_operation_command(AgentActorState::Pausing, AgentCommand::Resume),
        OperationCommandAction::Continue(AgentActorState::Running)
    );
    assert_eq!(
        reduce_operation_command(AgentActorState::Running, AgentCommand::Stop),
        OperationCommandAction::Stop
    );
    assert_eq!(
        reduce_operation_command(AgentActorState::Pausing, AgentCommand::Stop),
        OperationCommandAction::Stop
    );
}

#[tokio::test]
async fn residual_pause_survives_respawn_and_resume_merges_inbox() {
    let system = system_with_agent("residual").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("residual".to_owned()),
                actor_running: Set(false),
                actor_state: Set(AgentActorState::NoActor.to_string()),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();
    push_command(&system, "residual", AgentCommand::Pause).await;

    system
        .message_agent(
            "residual",
            AbstractUserMessage {
                text: "wait for resume".to_owned(),
                media_list: Vec::new(),
            },
            Vec::new(),
        )
        .await
        .unwrap();
    let paused = wait_for_actor_state(&system, "residual", AgentActorState::Paused).await;
    assert!(paused.actor_running);
    assert!(stored_messages(&system, "residual").await.is_empty());
    let inbox_count = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox::Entity::find()
                .filter(entity::agent_inbox::Column::AgentId.eq("residual"))
                .all(transaction)
                .await
        })
        .await
        .unwrap()
        .len();
    assert_eq!(inbox_count, 1);

    push_command(&system, "residual", AgentCommand::Resume).await;
    let terminal = wait_for_actor_state(&system, "residual", AgentActorState::NoActor).await;
    assert!(!terminal.actor_running);
    let messages = stored_messages(&system, "residual").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].text.as_deref(),
        Some("（真实用户）\nwait for resume")
    );
}

#[tokio::test]
async fn pausing_state_is_preserved_during_recovery() {
    let system = system_with_agent("recovery").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("recovery".to_owned()),
                actor_state: Set(AgentActorState::Pausing.to_string()),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();

    spawn_agent_actor(system.clone(), "recovery".to_owned()).unwrap();
    wait_for_actor_state(&system, "recovery", AgentActorState::Paused).await;
    push_command(&system, "recovery", AgentCommand::Stop).await;
    wait_for_actor_state(&system, "recovery", AgentActorState::Stopped).await;
    push_command(&system, "recovery", AgentCommand::Resume).await;
    wait_for_actor_state(&system, "recovery", AgentActorState::NoActor).await;
}

#[tokio::test]
async fn inference_pause_finishes_output_before_pausing() {
    let system = system_with_agent("inference-pause").await;
    let mut events = system
        .agent_event_hub()
        .subscribe("inference-pause")
        .await
        .unwrap();
    let command_queue = actor_command_queue(&system, "inference-pause")
        .await
        .unwrap();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let request = provider::stream_request_for_test(receiver);
    let task_system = system.clone();
    let task = tokio::spawn(async move {
        drive_inference_request(
            &task_system,
            "inference-pause",
            &command_queue,
            AgentActorState::Running,
            request,
        )
        .await
    });

    push_command(&system, "inference-pause", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "inference-pause", AgentActorState::Pausing).await;
    for delta in successful_output_deltas("paused answer") {
        sender.send(delta).await.unwrap();
    }
    drop(sender);

    let state = task.await.unwrap().unwrap().unwrap();
    assert_eq!(state, AgentActorState::Paused);
    let messages = stored_messages(&system, "inference-pause").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text.as_deref(), Some("paused answer"));
    let mut inference_finished = false;
    while let Ok(event) = events.try_recv() {
        if let AgentEvent::InferenceFinished { is_error } = event {
            assert!(!is_error);
            inference_finished = true;
        }
    }
    assert!(inference_finished);
}

#[tokio::test]
async fn inference_pause_can_resume_and_upgrade_to_stop() {
    let system = system_with_agent("inference-resume").await;
    let command_queue = actor_command_queue(&system, "inference-resume")
        .await
        .unwrap();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let request = provider::stream_request_for_test(receiver);
    let task_system = system.clone();
    let task_queue = command_queue.clone();
    let task = tokio::spawn(async move {
        drive_inference_request(
            &task_system,
            "inference-resume",
            &task_queue,
            AgentActorState::Running,
            request,
        )
        .await
    });
    push_command(&system, "inference-resume", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "inference-resume", AgentActorState::Pausing).await;
    push_command(&system, "inference-resume", AgentCommand::Resume).await;
    wait_for_actor_state(&system, "inference-resume", AgentActorState::Running).await;
    for delta in successful_output_deltas("resumed answer") {
        sender.send(delta).await.unwrap();
    }
    drop(sender);
    assert_eq!(
        task.await.unwrap().unwrap().unwrap(),
        AgentActorState::Running
    );

    let command_queue = actor_command_queue(&system, "inference-resume")
        .await
        .unwrap();
    let (_sender, receiver) = tokio::sync::mpsc::channel(4);
    let request = provider::stream_request_for_test(receiver);
    let task_system = system.clone();
    let task = tokio::spawn(async move {
        drive_inference_request(
            &task_system,
            "inference-resume",
            &command_queue,
            AgentActorState::Running,
            request,
        )
        .await
    });
    push_command(&system, "inference-resume", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "inference-resume", AgentActorState::Pausing).await;
    push_command(&system, "inference-resume", AgentCommand::Stop).await;
    assert_eq!(
        task.await.unwrap().unwrap().unwrap(),
        AgentActorState::Stopped
    );
    assert_eq!(stored_messages(&system, "inference-resume").await.len(), 1);
}

#[tokio::test]
async fn tool_pause_can_resume_and_complete_normally() {
    let system = system_with_agent("tool-resume").await;
    let command_queue = actor_command_queue(&system, "tool-resume").await.unwrap();
    let cancellation = CancellationToken::new();
    let (result_sender, result_receiver) = tokio::sync::oneshot::channel();
    let tool_future = async move {
        let result = result_receiver.await.unwrap();
        Ok::<ToolExecResult, ToolStoreExecuteError>(Some(Ok(result)))
    };
    let task_system = system.clone();
    let task = tokio::spawn(async move {
        drive_tool_execution(
            &task_system,
            "tool-resume",
            &command_queue,
            "call-resume".to_owned(),
            "read_text".to_owned(),
            None,
            cancellation,
            tool_future,
        )
        .await
    });

    push_command(&system, "tool-resume", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "tool-resume", AgentActorState::Pausing).await;
    push_command(&system, "tool-resume", AgentCommand::Resume).await;
    wait_for_actor_state(&system, "tool-resume", AgentActorState::Running).await;
    assert!(
        result_sender
            .send(RawToolResult {
                text: "actual result".to_owned(),
                media_list: Vec::new(),
            })
            .is_ok()
    );
    assert_eq!(task.await.unwrap().unwrap(), AgentActorState::Running);
    let messages = stored_messages(&system, "tool-resume").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].text.as_deref(),
        Some("（工具执行成功：read_text）\nactual result")
    );
}

#[tokio::test]
async fn tool_pause_can_upgrade_to_stop_with_one_unknown_result() {
    let system = system_with_agent("tool-stop").await;
    let command_queue = actor_command_queue(&system, "tool-stop").await.unwrap();
    let cancellation = CancellationToken::new();
    let tool_cancellation = cancellation.clone();
    let tool_future = async move {
        tool_cancellation.cancelled().await;
        Ok::<ToolExecResult, ToolStoreExecuteError>(None)
    };
    let task_system = system.clone();
    let task = tokio::spawn(async move {
        drive_tool_execution(
            &task_system,
            "tool-stop",
            &command_queue,
            "call-stop".to_owned(),
            "read_text".to_owned(),
            None,
            cancellation,
            tool_future,
        )
        .await
    });

    push_command(&system, "tool-stop", AgentCommand::Pause).await;
    wait_for_actor_state(&system, "tool-stop", AgentActorState::Pausing).await;
    push_command(&system, "tool-stop", AgentCommand::Stop).await;
    assert_eq!(task.await.unwrap().unwrap(), AgentActorState::Stopped);
    let messages = stored_messages(&system, "tool-stop").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].tool_call_id.as_deref(), Some("call-stop"));
    assert_eq!(
        messages[0].text.as_deref(),
        Some("（工具被取消：read_text）")
    );
}
