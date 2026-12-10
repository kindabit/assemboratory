use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
};

use crate::{
    service::{
        persistence::entity,
        provider,
        provider_store::types::{Format, Preset},
    },
    system::System,
    types::{
        AbstractCotMessage, AbstractMessage, AbstractMessageType, AbstractOutputMessage,
        AbstractSystemMessage, AbstractToolCallMessage, AbstractToolResultMessage,
        AbstractUserMessage,
    },
};

use super::*;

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
                actor_state: Set("Running".to_owned()),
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

fn tool_call(id: &str) -> AbstractToolCallMessage {
    AbstractToolCallMessage {
        id: id.to_owned(),
        name: "read_text".to_owned(),
        arguments: r#"{"path":"README.md"}"#.to_owned(),
    }
}

#[tokio::test]
async fn heartbeat_due_uses_both_timestamps_and_ignores_actor_state() {
    let system = system_with_agent("heartbeat-predicate").await;
    let mut agent = stored_agent(&system, "heartbeat-predicate").await;
    agent.context_size = 100;
    agent.cache_heartbeat_interval = 1;
    agent.cache_heartbeat_minimal_context = 100;
    agent.last_inference_request_time = Some(0);
    agent.last_cache_heartbeat_time = None;
    agent.max_cache_heartbeat_time = Some(120_000);
    agent.actor_running = true;
    agent.actor_state = "Paused".to_owned();

    assert!(heartbeat_due(&agent, 60_000));
    assert!(!heartbeat_due(&agent, 59_999));
    assert!(!heartbeat_due(&agent, 120_000));

    let mut recent_inference = agent.clone();
    recent_inference.last_cache_heartbeat_time = Some(0);
    recent_inference.last_inference_request_time = Some(59_999);
    assert!(!heartbeat_due(&recent_inference, 60_000));
    let mut recent_heartbeat = agent.clone();
    recent_heartbeat.last_cache_heartbeat_time = Some(59_999);
    assert!(!heartbeat_due(&recent_heartbeat, 60_000));

    let mut disabled = agent.clone();
    disabled.cache_heartbeat_interval = 0;
    assert!(!heartbeat_due(&disabled, 60_000));
    let mut without_deadline = agent.clone();
    without_deadline.max_cache_heartbeat_time = None;
    assert!(!heartbeat_due(&without_deadline, 60_000));
    let mut below_threshold = agent.clone();
    below_threshold.context_size = 99;
    assert!(!heartbeat_due(&below_threshold, 60_000));
    let mut no_inference = agent.clone();
    no_inference.last_inference_request_time = None;
    assert!(!heartbeat_due(&no_inference, 60_000));
    let mut archived = agent.clone();
    archived.archived = true;
    assert!(!heartbeat_due(&archived, 60_000));
    let mut overflowing_interval = agent;
    overflowing_interval.cache_heartbeat_interval = i64::MAX;
    assert!(!heartbeat_due(&overflowing_interval, i64::MAX - 1));
}

#[tokio::test]
async fn heartbeat_claim_is_atomic_and_ignores_actor_state_and_inbox() {
    let system = system_with_agent("heartbeat-claim").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("heartbeat-claim".to_owned()),
                context_size: Set(100),
                cache_heartbeat_interval: Set(1),
                cache_heartbeat_minimal_context: Set(100),
                last_inference_request_time: Set(Some(0)),
                max_cache_heartbeat_time: Set(Some(180_000)),
                ..Default::default()
            }
            .update(transaction)
            .await?;
            entity::agent_inbox::ActiveModel {
                id: NotSet,
                agent_id: Set("heartbeat-claim".to_owned()),
                cut_in: Set(false),
                message_type: Set(AbstractMessageType::User.to_string()),
                text: Set(Some("pending user message".to_owned())),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await?;
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("heartbeat-claim".to_owned()),
                message_type: Set(AbstractMessageType::Output.to_string()),
                text: Set(Some("existing answer".to_owned())),
                tool_call_id: Set(None),
                tool_name: Set(None),
                tool_arguments: Set(None),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await?;
            Ok::<_, sea_orm::DbErr>(())
        })
        .await
        .unwrap();

    let (first, second) = tokio::join!(
        claim_cache_heartbeat(&system, "heartbeat-claim", 60_000),
        claim_cache_heartbeat(&system, "heartbeat-claim", 60_000),
    );
    assert_eq!(
        usize::from(first.unwrap().is_some()) + usize::from(second.unwrap().is_some()),
        1
    );
    assert!(
        claim_cache_heartbeat(&system, "heartbeat-claim", 60_000)
            .await
            .unwrap()
            .is_none()
    );
    let later = claim_cache_heartbeat(&system, "heartbeat-claim", 120_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(later.0.last_cache_heartbeat_time, Some(120_000));
    assert_eq!(later.0.last_inference_request_time, Some(0));

    let agent = stored_agent(&system, "heartbeat-claim").await;
    assert!(agent.actor_running);
    assert_eq!(agent.actor_state, "Running");
    let messages = stored_messages(&system, "heartbeat-claim").await;
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].message_type,
        AbstractMessageType::Output.to_string()
    );
    assert_eq!(messages[0].text.as_deref(), Some("existing answer"));
    let inbox_count = system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox::Entity::find()
                .filter(entity::agent_inbox::Column::AgentId.eq("heartbeat-claim"))
                .all(transaction)
                .await
        })
        .await
        .unwrap()
        .len();
    assert_eq!(inbox_count, 1);
}

#[test]
fn heartbeat_history_fills_only_missing_tool_results_and_appends_temporary_user() {
    let completed = complete_heartbeat_history(vec![
        AbstractMessage::User(AbstractUserMessage {
            text: "run tools".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::ToolCall(tool_call("call-1")),
        AbstractMessage::ToolCall(tool_call("call-2")),
        AbstractMessage::ToolCall(tool_call("call-3")),
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id: "call-1".to_owned(),
            text: "actual result".to_owned(),
            media_list: Vec::new(),
        }),
    ])
    .unwrap()
    .unwrap();

    assert_eq!(completed.len(), 8);
    provider::validate_message_sequence(&completed).unwrap();
    assert!(matches!(
        &completed[4],
        AbstractMessage::ToolResult(result) if result.id == "call-1" && result.text == "actual result"
    ));
    assert!(matches!(
        &completed[5],
        AbstractMessage::ToolResult(result) if result.id == "call-2"
    ));
    assert!(matches!(
        &completed[6],
        AbstractMessage::ToolResult(result) if result.id == "call-3"
    ));
    assert!(matches!(
        &completed[7],
        AbstractMessage::User(user) if user.text == "Cache keepalive. Reply with OK."
    ));

    let mismatch = complete_heartbeat_history(vec![
        AbstractMessage::ToolCall(tool_call("expected")),
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id: "unexpected".to_owned(),
            text: String::new(),
            media_list: Vec::new(),
        }),
    ]);
    assert!(mismatch.is_err());
}

#[test]
fn heartbeat_history_repairs_out_of_order_and_interrupted_tool_results() {
    let out_of_order = complete_heartbeat_history(vec![
        AbstractMessage::User(AbstractUserMessage {
            text: "run tools".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::ToolCall(tool_call("call-a")),
        AbstractMessage::ToolCall(tool_call("call-b")),
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id: "call-b".to_owned(),
            text: "actual B".to_owned(),
            media_list: Vec::new(),
        }),
    ])
    .unwrap()
    .unwrap();
    provider::validate_message_sequence(&out_of_order).unwrap();
    assert!(matches!(
        &out_of_order[3],
        AbstractMessage::ToolResult(result) if result.id == "call-a" && result.text.contains("placeholder")
    ));
    assert!(matches!(
        &out_of_order[4],
        AbstractMessage::ToolResult(result) if result.id == "call-b" && result.text == "actual B"
    ));

    let interrupted = complete_heartbeat_history(vec![
        AbstractMessage::User(AbstractUserMessage {
            text: "run tools".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::ToolCall(tool_call("call-a")),
        AbstractMessage::ToolCall(tool_call("call-b")),
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id: "call-a".to_owned(),
            text: "actual A".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::Output(AbstractOutputMessage {
            text: "assistant content".to_owned(),
        }),
        AbstractMessage::User(AbstractUserMessage {
            text: "next turn".to_owned(),
            media_list: Vec::new(),
        }),
    ])
    .unwrap()
    .unwrap();
    provider::validate_message_sequence(&interrupted).unwrap();
    assert!(matches!(
        &interrupted[4],
        AbstractMessage::ToolResult(result) if result.id == "call-b"
    ));
    assert!(matches!(
        &interrupted[5],
        AbstractMessage::Output(output) if output.text == "assistant content"
    ));

    let interrupted_by_call = complete_heartbeat_history(vec![
        AbstractMessage::ToolCall(tool_call("call-a")),
        AbstractMessage::ToolCall(tool_call("call-b")),
        AbstractMessage::ToolResult(AbstractToolResultMessage {
            id: "call-a".to_owned(),
            text: "actual A".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::ToolCall(tool_call("call-c")),
    ])
    .unwrap()
    .unwrap();
    provider::validate_message_sequence(&interrupted_by_call).unwrap();
}

#[test]
fn heartbeat_history_replaces_all_trailing_users_and_skips_invalid_tails() {
    let completed = complete_heartbeat_history(vec![
        AbstractMessage::User(AbstractUserMessage {
            text: "first question".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::Output(AbstractOutputMessage {
            text: "answer".to_owned(),
        }),
        AbstractMessage::User(AbstractUserMessage {
            text: "pending one".to_owned(),
            media_list: Vec::new(),
        }),
        AbstractMessage::User(AbstractUserMessage {
            text: "pending two".to_owned(),
            media_list: Vec::new(),
        }),
    ])
    .unwrap()
    .unwrap();

    assert_eq!(completed.len(), 4);
    assert!(matches!(
        &completed[0],
        AbstractMessage::User(user) if user.text == "first question"
    ));
    for message in &completed[2..] {
        assert!(matches!(
            message,
            AbstractMessage::User(user) if user.text == "Cache keepalive. Reply with OK."
        ));
    }
    provider::validate_message_sequence(&completed).unwrap();

    let empty = complete_heartbeat_history(Vec::new()).unwrap();
    assert!(empty.is_none());
    let cot = complete_heartbeat_history(vec![AbstractMessage::Cot(AbstractCotMessage {
        text: "reasoning".to_owned(),
    })])
    .unwrap();
    assert!(cot.is_none());
    let system = complete_heartbeat_history(vec![AbstractMessage::System(AbstractSystemMessage {
        text: "system".to_owned(),
    })])
    .unwrap();
    assert!(system.is_none());
}

#[tokio::test]
async fn skipped_heartbeat_history_does_not_record_a_request_time() {
    let system = system_with_agent("heartbeat-skip").await;
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set("heartbeat-skip".to_owned()),
                context_size: Set(100),
                cache_heartbeat_interval: Set(1),
                cache_heartbeat_minimal_context: Set(0),
                last_inference_request_time: Set(Some(0)),
                max_cache_heartbeat_time: Set(Some(120_000)),
                ..Default::default()
            }
            .update(transaction)
            .await?;
            entity::agent_message::ActiveModel {
                id: NotSet,
                agent_id: Set("heartbeat-skip".to_owned()),
                message_type: Set(AbstractMessageType::Cot.to_string()),
                text: Set(Some("invalid trailing reasoning".to_owned())),
                tool_call_id: Set(None),
                tool_name: Set(None),
                tool_arguments: Set(None),
                async_tool_execution_id: Set(None),
                created_at: Set(0),
            }
            .insert(transaction)
            .await?;
            Ok::<_, sea_orm::DbErr>(())
        })
        .await
        .unwrap();

    assert!(
        claim_cache_heartbeat(&system, "heartbeat-skip", 60_000)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        stored_agent(&system, "heartbeat-skip")
            .await
            .last_cache_heartbeat_time,
        None
    );
}
