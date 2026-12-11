use std::time::Duration;

use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use http_body_util::BodyExt;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use super::{router, spa_history_fallback_from};
use crate::{
    System,
    service::{
        agent_actor::AgentActorState,
        persistence::entity,
        provider_store::types::{Format, Preset},
        tool_store::Interaction,
    },
};

async fn post(app: &Router, path: &str, body: Option<Value>) -> Response<Body> {
    let builder = Request::builder().method("POST").uri(path);
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn get_browser_media(app: &Router, media_id: &str, range: Option<&str>) -> Response<Body> {
    let mut request = Request::builder()
        .method("GET")
        .uri(format!("/blob/get-media/{media_id}"));
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn get_browser_preview(app: &Router, media_id: &str) -> Response<Body> {
    app.clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/blob/get-preview/{media_id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn post_with_request_id(
    app: &Router,
    path: &str,
    request_id: &str,
    body: Value,
) -> Response<Body> {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-request-id", request_id)
        .body(Body::from(body.to_string()))
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

fn push_text_part(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
        .as_bytes(),
    );
}

fn push_file_part(
    body: &mut Vec<u8>,
    boundary: &str,
    name: &str,
    filename: &str,
    content_type: &str,
    data: &[u8],
) {
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(b"\r\n");
}

async fn post_multipart(
    app: &Router,
    path: &str,
    request_id: &str,
    boundary: &str,
    mut body: Vec<u8>,
) -> Response<Body> {
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("x-request-id", request_id)
        .body(Body::from(body))
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn json_body(response: Response<Body>) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

async fn successful_json(app: &Router, path: &str, body: Option<Value>) -> Value {
    let (status, body) = json_body(post(app, path, body).await).await;
    assert_eq!(status, StatusCode::OK, "unexpected response: {body}");
    body
}

async fn successful_json_with_request_id(
    app: &Router,
    path: &str,
    request_id: &str,
    body: Value,
) -> Value {
    let (status, body) = json_body(post_with_request_id(app, path, request_id, body).await).await;
    assert_eq!(status, StatusCode::OK, "unexpected response: {body}");
    body
}

fn network_parameter() -> Value {
    json!({
        "connection_timeout": 1000,
        "streaming_first_token_timeout": 2000,
        "streaming_sse_timeout": 3000,
        "non_streaming_response_timeout": 4000,
    })
}

async fn insert_presets(system: &System) {
    system
        .persistence()
        .transaction(async |transaction| {
            for name in ["primary", "secondary"] {
                entity::agent_preset::ActiveModel {
                    name: Set(name.to_owned()),
                    description: Set("original".to_owned()),
                    provider_id: Set("unused".to_owned()),
                    model_id: Set("unused".to_owned()),
                    format: Set(Format::OpenAIChatCompletions.to_string()),
                    preset: Set(Preset::Off.to_string()),
                    network_parameter: Set(network_parameter()),
                    network_error_retry: Set(0),
                    server_error_retry: Set(0),
                    malformed_output_retry: Set(0),
                    cache_heartbeat_interval: Set(0),
                    cache_heartbeat_minimal_context: Set(0),
                    key_ref: Set("shared test key".to_owned()),
                }
                .insert(transaction)
                .await?;
            }
            Ok::<_, sea_orm::DbErr>(())
        })
        .await
        .unwrap();
}

async fn set_actor_running(system: &System, agent_id: &str, running: bool) {
    let agent_id = agent_id.to_owned();
    let state = if running {
        AgentActorState::Running
    } else {
        AgentActorState::NoActor
    };
    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent::ActiveModel {
                id: Set(agent_id),
                actor_running: Set(running),
                actor_state: Set(state.to_string()),
                ..Default::default()
            }
            .update(transaction)
            .await
        })
        .await
        .unwrap();
}

async fn next_sse_frame(response: Response<Body>) -> String {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/event-stream"
    );
    let mut body = response.into_body();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let frame = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
        if frame.lines().any(|line| line.starts_with("data:")) {
            return frame;
        }
    }
}

#[tokio::test]
async fn sse_emits_a_non_data_subscription_frame_immediately() {
    let system = System::new("sqlite::memory:").await.unwrap();
    let app = router(system, CancellationToken::new());
    let response = post(&app, "/server/listen-server-event", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-cache"
    );
    assert_eq!(response.headers().get("x-accel-buffering").unwrap(), "no");

    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .expect("Firefox must not wait for the 15-second keep-alive")
        .unwrap()
        .unwrap();
    let frame = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(
        frame.contains(": subscribed"),
        "unexpected first frame: {frame:?}"
    );
    assert!(!frame.contains("data:"));
}

#[tokio::test]
async fn sse_ends_when_http_shutdown_is_cancelled() {
    let system = System::new("sqlite::memory:").await.unwrap();
    let shutdown = CancellationToken::new();
    let app = router(system, shutdown.clone());
    let response = post(&app, "/server/listen-server-event", None).await;
    let body = response.into_body();

    shutdown.cancel();
    // SSE 不等待 System 清理，也不依赖事件 topic 关闭。
    tokio::time::timeout(Duration::from_secs(2), body.collect())
        .await
        .expect("SSE must end when HTTP shutdown starts")
        .unwrap();
}

#[tokio::test]
async fn every_system_interface_is_available_over_http() {
    let system = System::new("sqlite::memory:").await.unwrap();
    insert_presets(&system).await;
    let app = router(system.clone(), CancellationToken::new());

    let providers = successful_json(&app, "/provider/list-available-provider", None).await;
    assert!(
        providers
            .as_array()
            .unwrap()
            .iter()
            .any(|provider| { provider["id"] == "commandcode" })
    );

    let upsert = json!({
        "name": "primary",
        "description": "updated through HTTP",
        "provider_id": "commandcode",
        "model_id": "deepseek/deepseek-v4.1-flash",
        "format": "OpenAIChatCompletions",
        "preset": "High",
        "key": null,
        "network_parameter": network_parameter(),
        "network_error_retry": 1,
        "server_error_retry": 2,
        "malformed_output_retry": 3,
        "cache_heartbeat_interval": 5,
        "cache_heartbeat_minimal_context": 100,
    });
    let (status, body) = json_body(
        post(
            &app,
            "/agent-preset/upsert-agent-preset",
            Some(upsert.clone()),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unexpected response: {body}"
    );
    let (status, preset) = json_body(
        post_with_request_id(
            &app,
            "/agent-preset/upsert-agent-preset",
            "upsert-request",
            upsert.clone(),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "unexpected response: {preset}");
    assert_eq!(preset["description"], "updated through HTTP");
    assert_eq!(preset["network_error_retry"], 1);
    assert_eq!(preset["server_error_retry"], 2);
    assert_eq!(preset["malformed_output_retry"], 3);
    assert_eq!(preset["cache_heartbeat_interval"], 5);
    assert_eq!(preset["cache_heartbeat_minimal_context"], 100);
    assert!(preset.get("key").is_none());

    let mut duplicate_upsert = upsert;
    duplicate_upsert["description"] = json!("must not be applied");
    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent-preset/upsert-agent-preset",
            "upsert-request",
            duplicate_upsert,
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "unexpected response: {body}");
    assert_eq!(body["error"], "duplicated request");

    let presets = successful_json(&app, "/agent-preset/list-agent-presets", None).await;
    assert_eq!(presets.as_array().unwrap().len(), 2);
    assert_eq!(presets[0]["description"], "updated through HTTP");

    let cwd = std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let listing =
        successful_json(&app, "/server/list-directory", Some(json!({ "path": cwd }))).await;
    assert!(listing["current_path"].is_string());
    assert!(listing["directories"].is_array());

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/create-agent",
            "invalid-cwd-request",
            json!({
                "agent_name": "invalid cwd",
                "agent_preset_name": "primary",
                "cwd": "relative",
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unexpected response: {body}"
    );

    let create = json!({
        "agent_name": "HTTP agent",
        "agent_preset_name": "primary",
        "cwd": std::env::current_dir().unwrap().to_string_lossy(),
    });
    let agent = successful_json_with_request_id(
        &app,
        "/agent/create-agent",
        "create-request",
        create.clone(),
    )
    .await;
    let agent_id = agent["id"].as_str().unwrap().to_owned();
    assert_eq!(
        agent["cwd"],
        std::env::current_dir().unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(agent["cache_heartbeat_interval"], 5);
    assert_eq!(agent["cache_heartbeat_minimal_context"], 100);
    assert_eq!(agent["auto_mode"], false);
    assert_eq!(agent["context_size"], 0);
    assert_eq!(agent["max_cache_heartbeat_time"], Value::Null);
    let (status, _) = json_body(
        post_with_request_id(&app, "/agent/create-agent", "create-request", create).await,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let agents = successful_json(&app, "/agent/list-agents", None).await;
    assert_eq!(agents.as_array().unwrap().len(), 1);
    assert_eq!(agents[0]["id"], agent_id);

    let configured = successful_json_with_request_id(
        &app,
        "/agent/config-agent",
        "config-request",
        json!({
            "agent_id": agent_id,
            "parameter": {
                "provider_id": "commandcode",
                "model_id": "deepseek/deepseek-v4.1-flash",
                "format": "OpenAIChatCompletions",
                "preset": "Low",
                "key": null,
                "network_parameter": network_parameter(),
                "network_error_retry": 1,
                "server_error_retry": 2,
                "malformed_output_retry": 3,
                "cache_heartbeat_interval": 5,
                "cache_heartbeat_minimal_context": 100,
                "auto_mode": true,
            },
        }),
    )
    .await;
    assert_eq!(configured["preset"], "Low");
    assert_eq!(configured["network_error_retry"], 1);
    assert_eq!(configured["server_error_retry"], 2);
    assert_eq!(configured["malformed_output_retry"], 3);
    assert_eq!(configured["cache_heartbeat_interval"], 5);
    assert_eq!(configured["cache_heartbeat_minimal_context"], 100);
    assert_eq!(configured["auto_mode"], true);
    assert_eq!(configured["max_cache_heartbeat_time"], Value::Null);

    let statistics = successful_json(
        &app,
        "/usage-statistics/query-usage-statistics",
        Some(json!({})),
    )
    .await;
    assert!(statistics["rows"].as_array().unwrap().is_empty());
    assert_eq!(statistics["summary"]["request_count"], 0);
    assert_eq!(statistics["total"], 0);
    let (status, _) = json_body(
        post(
            &app,
            "/usage-statistics/query-usage-statistics",
            Some(json!({ "start_time": 2, "end_time": 1 })),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let toggled = successful_json_with_request_id(
        &app,
        "/agent/toggle-cache-heartbeat",
        "toggle-heartbeat-request",
        json!({
            "agent_id": agent_id,
            "max_cache_heartbeat_time": 2_000_000_000_000_i64,
        }),
    )
    .await;
    assert_eq!(toggled["max_cache_heartbeat_time"], 2_000_000_000_000_i64);

    let empty_snapshot = successful_json(
        &app,
        "/agent/get-agent-snapshot",
        Some(json!({ "agent_id": agent_id })),
    )
    .await;
    let messages = empty_snapshot["message"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["message_type"], "System");
    assert!(
        messages[0]["text"]
            .as_str()
            .unwrap()
            .contains("Assemboratory")
    );
    assert!(empty_snapshot["inbox"].as_array().unwrap().is_empty());
    assert!(
        empty_snapshot["asyncToolCalls"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    set_actor_running(&system, &agent_id, true).await;
    let agent_events = post(
        &app,
        "/agent/listen-agent-event",
        Some(json!({ "agent_id": agent_id })),
    )
    .await;

    let preview = b"RIFF\x04\x00\x00\x00WEBP".to_vec();
    let boundary = "assemboratory-http-test";
    let mut multipart = Vec::new();
    push_text_part(&mut multipart, boundary, "agent_id", &agent_id);
    push_text_part(&mut multipart, boundary, "text", "message with media");
    push_file_part(
        &mut multipart,
        boundary,
        "media",
        "media.png",
        "image/png",
        &[1, 2, 3],
    );
    push_file_part(
        &mut multipart,
        boundary,
        "preview",
        "preview.webp",
        "image/webp",
        &preview,
    );
    push_file_part(
        &mut multipart,
        boundary,
        "media",
        "pixel.gif",
        "image/gif",
        &[4, 5],
    );
    let (status, body) = json_body(
        post_multipart(
            &app,
            "/agent/message-agent",
            "message-request",
            boundary,
            multipart,
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "unexpected response: {body}"
    );
    let event = next_sse_frame(agent_events).await;
    assert!(event.contains("NewInbox"), "unexpected SSE event: {event}");

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/command-agent",
            "command-request",
            json!({
                "agent_id": agent_id,
                "agent_command": "Stop",
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "unexpected response: {body}"
    );

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/cancel-async-tool",
            "cancel-async-tool-request",
            json!({
                "agent_id": agent_id,
                "async_tool_execution_id": "not-running",
            }),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "unexpected response: {body}");

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/resolve-tool-interaction",
            "resolve-tool-interaction-request",
            json!({
                "agent_id": agent_id,
                "interaction_id": 1,
                "interaction_result": {
                    "Approval": { "is_approved": true, "reject_reason": "" },
                },
            }),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "unexpected response: {body}");

    let snapshot = successful_json(
        &app,
        "/agent/get-agent-snapshot",
        Some(json!({ "agent_id": agent_id })),
    )
    .await;
    let media_id = snapshot["inbox"][0]["medias"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(snapshot["inbox"][0]["medias"][0]["size"], 3);
    assert_eq!(snapshot["inbox"][0]["medias"][0]["has_preview"], true);
    assert_eq!(snapshot["inbox"][0]["medias"][1]["mime"], "image/gif");
    assert_eq!(snapshot["inbox"][0]["medias"][1]["size"], 2);
    assert_eq!(snapshot["inbox"][0]["medias"][1]["has_preview"], false);
    assert_eq!(snapshot["inbox"][0]["cut_in"], false);

    let inbox_id = snapshot["inbox"][0]["id"].as_i64().unwrap();
    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/user-message-cut-in",
            "user-message-cut-in-request",
            json!({ "inbox_id": inbox_id }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "unexpected response: {body}"
    );
    let snapshot = successful_json(
        &app,
        "/agent/get-agent-snapshot",
        Some(json!({ "agent_id": agent_id })),
    )
    .await;
    assert_eq!(snapshot["inbox"][0]["cut_in"], true);

    let history = successful_json(
        &app,
        "/agent/get-agent-history",
        Some(json!({ "agent_id": agent_id, "message_id": 0 })),
    )
    .await;
    assert!(history.as_array().unwrap().is_empty());

    let full = get_browser_media(&app, &media_id, None).await;
    assert_eq!(full.status(), StatusCode::OK);
    assert_eq!(full.headers().get(header::ACCEPT_RANGES).unwrap(), "bytes");
    assert_eq!(full.headers().get(header::CONTENT_LENGTH).unwrap(), "3");
    let full = full.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(full.as_ref(), [1, 2, 3]);

    for range in ["bytes=1-2", "bytes=1-", "bytes=-2"] {
        let partial = get_browser_media(&app, &media_id, Some(range)).await;
        assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(
            partial.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes 1-2/3"
        );
        let partial = partial.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(partial.as_ref(), [2, 3], "{range}");
    }
    let invalid = get_browser_media(&app, &media_id, Some("bytes=3-")).await;
    assert_eq!(invalid.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let preview_response = get_browser_preview(&app, &media_id).await;
    assert_eq!(preview_response.status(), StatusCode::OK);
    assert_eq!(
        preview_response
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap(),
        "image/webp"
    );
    let returned_preview = preview_response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    assert_eq!(returned_preview.as_ref(), preview);
    let no_preview_id = snapshot["inbox"][0]["medias"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let no_preview = get_browser_preview(&app, &no_preview_id).await;
    assert_eq!(no_preview.status(), StatusCode::NO_CONTENT);

    set_actor_running(&system, &agent_id, false).await;
    let server_events = post(&app, "/server/listen-server-event", None).await;
    let archived = successful_json_with_request_id(
        &app,
        "/agent/archive-agent",
        "archive-request",
        json!({ "agent_id": agent_id }),
    )
    .await;
    assert_eq!(archived["archived"], true);
    let event = next_sse_frame(server_events).await;
    assert!(
        event.contains("AgentUpdate"),
        "unexpected SSE event: {event}"
    );

    system
        .persistence()
        .transaction(async |transaction| {
            entity::agent_inbox_media::Entity::delete_many()
                .exec(transaction)
                .await?;
            entity::agent_inbox::Entity::delete_many()
                .exec(transaction)
                .await?;
            Ok::<_, sea_orm::DbErr>(())
        })
        .await
        .unwrap();

    let unarchived = successful_json_with_request_id(
        &app,
        "/agent/unarchive-agent",
        "unarchive-request",
        json!({ "agent_id": agent_id }),
    )
    .await;
    assert_eq!(unarchived["archived"], false);
    successful_json_with_request_id(
        &app,
        "/agent/archive-agent",
        "archive-again-request",
        json!({ "agent_id": agent_id }),
    )
    .await;
    let deleted = successful_json_with_request_id(
        &app,
        "/agent/delete-agent",
        "delete-request",
        json!({ "agent_id": agent_id }),
    )
    .await;
    assert_eq!(deleted["id"], agent_id);

    let deleted_preset = successful_json_with_request_id(
        &app,
        "/agent-preset/delete-agent-preset",
        "delete-preset-request",
        json!({ "name": "primary" }),
    )
    .await;
    assert_eq!(deleted_preset["name"], "primary");

    let requests = system
        .persistence()
        .transaction(async |transaction| {
            entity::accepted_request::Entity::find()
                .all(transaction)
                .await
        })
        .await
        .unwrap();
    let expected_operations = [
        ("upsert-request", "upsert_agent_preset"),
        ("invalid-cwd-request", "create_agent"),
        ("create-request", "create_agent"),
        ("config-request", "config_agent"),
        ("toggle-heartbeat-request", "toggle_cache_heartbeat"),
        ("message-request", "message_agent"),
        ("user-message-cut-in-request", "user_message_cut_in"),
        ("command-request", "command_agent"),
        ("cancel-async-tool-request", "cancel_async_tool"),
        (
            "resolve-tool-interaction-request",
            "resolve_tool_interaction",
        ),
        ("archive-request", "archive_agent"),
        ("unarchive-request", "unarchive_agent"),
        ("archive-again-request", "archive_agent"),
        ("delete-request", "delete_agent"),
        ("delete-preset-request", "delete_agent_preset"),
    ];
    assert_eq!(requests.len(), expected_operations.len());
    for (request_id, operation) in expected_operations {
        assert!(
            requests
                .iter()
                .any(|request| request.request_id == request_id && request.operation == operation),
            "missing request registration for {operation}"
        );
    }
}

#[tokio::test]
async fn resolve_tool_interaction_settles_a_pending_interaction_over_http() {
    use crate::service::tool_store::InteractionResult;

    let system = System::new("sqlite::memory:").await.unwrap();
    let agent_id = "interaction-agent";
    system
        .agent_event_hub()
        .create_topic(agent_id)
        .await
        .unwrap();
    let app = router(system.clone(), CancellationToken::new());
    let (interaction_id, response) = system
        .tool_store()
        .register_interaction_for_test(
            &system,
            agent_id,
            Interaction::Approval {
                message: "run shell".to_owned(),
            },
        )
        .await;

    // 变体不匹配的结算不消费交互
    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/resolve-tool-interaction",
            "mismatch-request",
            json!({
                "agent_id": agent_id,
                "interaction_id": interaction_id,
                "interaction_result": "None",
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unexpected response: {body}"
    );
    assert_eq!(system.list_tool_interactions(agent_id).await.len(), 1);

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/resolve-tool-interaction",
            "resolve-request",
            json!({
                "agent_id": agent_id,
                "interaction_id": interaction_id,
                "interaction_result": {
                    "Approval": { "is_approved": false, "reject_reason": "too risky" },
                },
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "unexpected response: {body}"
    );
    assert!(matches!(
        response.await.unwrap(),
        InteractionResult::Approval {
            is_approved: false,
            reject_reason,
        } if reject_reason == "too risky"
    ));
    assert!(system.list_tool_interactions(agent_id).await.is_empty());
}

#[tokio::test]
async fn resolve_tool_interaction_settles_a_question_over_http() {
    use crate::service::tool_store::{InteractionResult, Question, QuestionOption};

    let system = System::new("sqlite::memory:").await.unwrap();
    let agent_id = "question-agent";
    system
        .agent_event_hub()
        .create_topic(agent_id)
        .await
        .unwrap();
    let app = router(system.clone(), CancellationToken::new());
    let (interaction_id, response) = system
        .tool_store()
        .register_interaction_for_test(
            &system,
            agent_id,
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
            },
        )
        .await;

    // 变体不匹配的结算不消费交互
    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/resolve-tool-interaction",
            "mismatched-question-request",
            json!({
                "agent_id": agent_id,
                "interaction_id": interaction_id,
                "interaction_result": {
                    "Approval": { "is_approved": true, "reject_reason": "" },
                },
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unexpected response: {body}"
    );
    assert_eq!(system.list_tool_interactions(agent_id).await.len(), 1);

    let (status, body) = json_body(
        post_with_request_id(
            &app,
            "/agent/resolve-tool-interaction",
            "resolve-question-request",
            json!({
                "agent_id": agent_id,
                "interaction_id": interaction_id,
                "interaction_result": {
                    "Question": {
                        "answers": [{ "selected_options": [1], "free_answer": "用 Go" }],
                    },
                },
            }),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "unexpected response: {body}"
    );
    assert!(matches!(
        response.await.unwrap(),
        InteractionResult::Question { answers }
            if answers.len() == 1
                && answers[0].selected_options == [1]
                && answers[0].free_answer == "用 Go"
    ));
    assert!(system.list_tool_interactions(agent_id).await.is_empty());
}

#[tokio::test]
async fn spa_history_fallback_serves_the_shell_only_for_html_navigations() {
    use axum::{middleware, routing::get};

    let directory = tempfile::tempdir().unwrap();
    let index = directory.path().join("index.html");
    let shell = "<!doctype html><title>shell</title>";
    tokio::fs::write(&index, shell).await.unwrap();

    // 用一个总是 404 的兜底代替静态目录，测试不依赖 `web/dist` 是否已构建。
    let app: Router = Router::new()
        .route("/", get(|| async { "root file" }))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(move |request, next| {
            spa_history_fallback_from(index.clone(), request, next)
        }));

    let send = |method: &str, uri: &str, accept: Option<&str>| {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(accept) = accept {
            builder = builder.header(header::ACCEPT, accept);
        }
        app.clone().oneshot(builder.body(Body::empty()).unwrap())
    };

    let navigation = send(
        "GET",
        "/mobile/agents/a1",
        Some("text/html,application/xhtml+xml"),
    )
    .await
    .unwrap();
    assert_eq!(navigation.status(), StatusCode::OK);
    assert_eq!(
        navigation.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/html; charset=utf-8"
    );
    assert_eq!(
        navigation.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-cache"
    );
    let body = navigation.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), shell.as_bytes());

    // 第二次打开时浏览器会带缓存校验头：仍然返回完整内容，而不是 304。
    let revalidated = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/mobile")
                .header(header::ACCEPT, "text/html")
                .header(header::IF_NONE_MATCH, "\"stale-etag\"")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revalidated.status(), StatusCode::OK);
    let body = revalidated.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), shell.as_bytes());

    let head_navigation = send("HEAD", "/desktop", Some("text/html")).await.unwrap();
    assert_eq!(head_navigation.status(), StatusCode::OK);

    let asset = send("GET", "/assets/missing.js", Some("*/*"))
        .await
        .unwrap();
    assert_eq!(asset.status(), StatusCode::NOT_FOUND);

    let post = send("POST", "/unknown", Some("text/html")).await.unwrap();
    assert_eq!(post.status(), StatusCode::NOT_FOUND);

    // 静态目录里真实存在的文件不受影响。
    let existing = send("GET", "/", Some("text/html")).await.unwrap();
    assert_eq!(existing.status(), StatusCode::OK);
    let body = existing.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.as_ref(), b"root file");

    // 前端还没有构建时保持 404。
    let missing_index = directory.path().join("missing.html");
    let without_shell: Router = Router::new()
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn(move |request, next| {
            spa_history_fallback_from(missing_index.clone(), request, next)
        }));
    let response = without_shell
        .oneshot(
            Request::builder()
                .uri("/mobile")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reads_and_writes_text_files_over_http() {
    let system = System::new("sqlite::memory:").await.unwrap();
    let app = router(system, CancellationToken::new());
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("note.txt");
    tokio::fs::write(&file, "original").await.unwrap();
    let path = file.to_str().unwrap();

    let listing = successful_json(
        &app,
        "/server/list-directory",
        Some(json!({ "path": directory.path().to_str().unwrap() })),
    )
    .await;
    assert!(
        listing["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "note.txt" && entry["path"] == path)
    );

    let read = successful_json(&app, "/server/read-file", Some(json!({ "path": path }))).await;
    assert_eq!(read["path"], path);
    assert_eq!(read["content"], "original");
    let hash = read["hash"].as_str().unwrap().to_owned();
    assert_eq!(hash.len(), 64);

    let written = successful_json(
        &app,
        "/server/write-file",
        Some(json!({
            "path": path,
            "content": "one\r\ntwo\rthree",
            "expected_hash": hash,
        })),
    )
    .await;
    let expected = if cfg!(windows) {
        "one\r\ntwo\r\nthree"
    } else {
        "one\ntwo\nthree"
    };
    assert_eq!(written["content"], expected);
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), expected);

    let (status, body) = json_body(
        post(
            &app,
            "/server/write-file",
            Some(json!({
                "path": path,
                "content": "must not be written",
                "expected_hash": "stale-hash",
            })),
        )
        .await,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "unexpected response: {body}"
    );
    assert_eq!(tokio::fs::read_to_string(&file).await.unwrap(), expected);

    let (status, _) = json_body(
        post(
            &app,
            "/server/read-file",
            Some(json!({ "path": "relative.txt" })),
        )
        .await,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
