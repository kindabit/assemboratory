mod agent;
mod agent_preset;
mod blob;
mod command_agent;
mod common;
mod listen_agent_event;
mod listen_server_event;
mod message_agent;
mod provider;

#[cfg(test)]
mod tests;

use axum::{Router, extract::DefaultBodyLimit, middleware, routing::post};
use tokio::net::TcpListener;

use crate::System;

pub async fn run_http_entrance(system: System) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:4000").await?;
    tracing::info!("Assemboratory server listening on http://127.0.0.1:4000");

    axum::serve(listener, router(system)).await?;

    Ok(())
}

fn router(system: System) -> Router {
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
            "/agent/message-agent",
            post(message_agent::message_agent).layer(DefaultBodyLimit::disable()),
        )
        .route("/agent/command-agent", post(command_agent::command_agent))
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
        .route("/blob/get-media", post(blob::get_media::get_media))
        .route("/blob/get-preview", post(blob::get_preview::get_preview))
        .layer(middleware::from_fn(common::request_id_middleware))
        .with_state(system)
}
