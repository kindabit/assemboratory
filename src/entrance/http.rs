mod agent;
mod agent_preset;
mod blob;
mod cancel_async_tool;
mod command_agent;
mod common;
mod listen_agent_event;
mod listen_server_event;
mod message_agent;
mod provider;
mod resolve_tool_interaction;
mod server_directory;
mod usage_statistics;
mod user_message_cut_in;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, FromRef, Request},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_http::services::ServeDir;

use crate::System;

#[derive(Clone)]
pub(crate) struct HttpState {
    system: System,
    shutdown: CancellationToken,
}

impl FromRef<HttpState> for System {
    fn from_ref(state: &HttpState) -> Self {
        state.system.clone()
    }
}

pub async fn run_http_entrance(
    system: System,
    address: &str,
    shutdown: CancellationToken,
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(address).await?;
    tracing::info!("Assemboratory server listening on http://{address}");

    axum::serve(listener, router(system, shutdown.clone()))
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;

    Ok(())
}

fn router(system: System, shutdown: CancellationToken) -> Router {
    Router::new()
        .route(
            "/provider/list-available-provider",
            post(provider::list_available_provider::list_available_providers),
        )
        .route(
            "/agent-preset/upsert-agent-preset",
            post(agent_preset::upsert_agent_preset::upsert_agent_preset),
        )
        .route(
            "/agent-preset/list-agent-presets",
            post(agent_preset::list_agent_presets::list_agent_presets),
        )
        .route(
            "/agent-preset/delete-agent-preset",
            post(agent_preset::delete_agent_preset::delete_agent_preset),
        )
        .route(
            "/agent/create-agent",
            post(agent::create_agent::create_agent),
        )
        .route(
            "/agent/archive-agent",
            post(agent::archive_agent::archive_agent),
        )
        .route(
            "/agent/unarchive-agent",
            post(agent::unarchive_agent::unarchive_agent),
        )
        .route(
            "/agent/delete-agent",
            post(agent::delete_agent::delete_agent),
        )
        .route(
            "/agent/config-agent",
            post(agent::config_agent::config_agent),
        )
        .route(
            "/agent/toggle-cache-heartbeat",
            post(agent::toggle_cache_heartbeat::toggle_cache_heartbeat),
        )
        .route(
            "/agent/message-agent",
            post(message_agent::message_agent).layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/agent/user-message-cut-in",
            post(user_message_cut_in::user_message_cut_in),
        )
        .route("/agent/command-agent", post(command_agent::command_agent))
        .route(
            "/agent/cancel-async-tool",
            post(cancel_async_tool::cancel_async_tool),
        )
        .route(
            "/agent/resolve-tool-interaction",
            post(resolve_tool_interaction::resolve_tool_interaction),
        )
        .route(
            "/agent/listen-agent-event",
            post(listen_agent_event::listen::listen_agent_event),
        )
        .route(
            "/agent/get-agent-snapshot",
            post(listen_agent_event::get_agent_snapshot::get_agent_snapshot),
        )
        .route(
            "/agent/get-agent-history",
            post(listen_agent_event::get_agent_history::get_agent_history),
        )
        .route(
            "/server/listen-server-event",
            post(listen_server_event::listen::listen_server_event),
        )
        .route(
            "/agent/list-agents",
            post(listen_server_event::list_agents::list_agents),
        )
        .route(
            "/server/list-directory",
            post(server_directory::list_server_directory),
        )
        .route(
            "/server/read-file",
            post(server_directory::read_server_file),
        )
        .route(
            "/server/write-file",
            post(server_directory::write_server_file),
        )
        .route(
            "/usage-statistics/query-usage-statistics",
            post(usage_statistics::query_usage_statistics),
        )
        .route(
            "/blob/get-media/{media_id}",
            get(blob::get_media::get_media),
        )
        .route(
            "/blob/get-preview/{media_id}",
            get(blob::get_preview::get_preview),
        )
        // `pnpm run build` 后由同一入口托管 React 前端；未构建时只影响静态文件，不影响 API。
        .fallback_service(ServeDir::new("web/dist"))
        .layer(middleware::from_fn(common::request_id_middleware))
        .layer(middleware::from_fn(spa_history_fallback))
        .with_state(HttpState { system, shutdown })
}

/// 前端入口文件，相对进程的工作目录。
const SPA_INDEX_PATH: &str = "web/dist/index.html";

/// 前端是单页应用：浏览器直接打开或刷新 `/mobile/...` 这类前端路由时，静态目录里没有对应文件，
/// 需要返回 `index.html`。
///
/// 只处理“浏览器导航到 HTML 页面”的 GET / HEAD 请求；API 请求与缺失的静态资源保持 404。
/// 每次都返回完整内容、不参与条件请求：静态目录的回退会把 304 变成 404，第二次打开就成了空页面。
async fn spa_history_fallback(request: Request, next: Next) -> Response {
    spa_history_fallback_from(PathBuf::from(SPA_INDEX_PATH), request, next).await
}

/// `spa_history_fallback` 的实现；入口文件路径作为参数，测试可以传入临时文件。
async fn spa_history_fallback_from(index: PathBuf, request: Request, next: Next) -> Response {
    let is_navigation = (request.method() == Method::GET || request.method() == Method::HEAD)
        && request
            .headers()
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|accept| accept.contains("text/html"));
    let response = next.run(request).await;
    if !is_navigation || response.status() != StatusCode::NOT_FOUND {
        return response;
    }
    let Ok(shell) = tokio::fs::read(index).await else {
        // 前端还没有构建：保持 404。
        return response;
    };
    let mut shell = Response::new(Body::from(shell));
    let headers = shell.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    shell
}
