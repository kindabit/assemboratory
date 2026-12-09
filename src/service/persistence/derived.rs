use serde::Serialize;

use crate::{
    service::{
        agent_actor::AgentActorState,
        persistence::entity,
        provider_store::types::{Format, Preset},
        tool_store::ToolSpec,
    },
    types::NetworkParameter,
};

#[derive(Clone, Serialize)]
pub struct AgentSanitized {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub cwd: String,
    pub auto_mode: bool,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
    pub context_size: i64,
    pub latest_tps: i32,
    pub latest_cache_hit_rate: f32,
    pub cache_heartbeat_interval: i64,
    pub cache_heartbeat_minimal_context: i64,
    pub last_inference_request_time: Option<i64>,
    pub last_cache_heartbeat_time: Option<i64>,
    pub max_cache_heartbeat_time: Option<i64>,
    pub initial_tools: Vec<ToolSpec>,
    pub actor_running: bool,
    pub archived: bool,
    pub actor_state: AgentActorState,
    pub error: Option<String>,
    pub created_at: i64,
}

impl From<entity::agent::Model> for AgentSanitized {
    fn from(model: entity::agent::Model) -> Self {
        Self {
            id: model.id,
            parent_id: model.parent_id,
            name: model.name,
            cwd: model.cwd,
            auto_mode: model.auto_mode,
            provider_id: model.provider_id,
            model_id: model.model_id,
            format: Format::from_string(&model.format)
                .expect(&format!("invalid format: {}", model.format)),
            preset: Preset::from_string(&model.preset)
                .expect(&format!("invalid preset: {}", model.preset)),
            network_parameter: serde_json::from_value(model.network_parameter.clone()).expect(
                &format!("invalid network parameter: {}", model.network_parameter),
            ),
            network_error_retry: model.network_error_retry,
            server_error_retry: model.server_error_retry,
            malformed_output_retry: model.malformed_output_retry,
            context_size: model.context_size,
            latest_tps: model.latest_tps,
            latest_cache_hit_rate: model.latest_cache_hit_rate,
            cache_heartbeat_interval: model.cache_heartbeat_interval,
            cache_heartbeat_minimal_context: model.cache_heartbeat_minimal_context,
            last_inference_request_time: model.last_inference_request_time,
            last_cache_heartbeat_time: model.last_cache_heartbeat_time,
            max_cache_heartbeat_time: model.max_cache_heartbeat_time,
            initial_tools: serde_json::from_value(model.initial_tools.clone()).unwrap_or_else(
                |error| panic!("invalid initial_tools {}: {error}", model.initial_tools),
            ),
            actor_running: model.actor_running,
            archived: model.archived,
            actor_state: AgentActorState::from_string(&model.actor_state)
                .expect(&format!("invalid actor state: {}", model.actor_state)),
            error: model.error,
            created_at: model.created_at,
        }
    }
}

#[derive(Serialize)]
pub struct AgentPresetSanitized {
    pub name: String,
    pub description: String,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
    pub cache_heartbeat_interval: i64,
    pub cache_heartbeat_minimal_context: i64,
}

impl From<entity::agent_preset::Model> for AgentPresetSanitized {
    fn from(model: entity::agent_preset::Model) -> Self {
        Self {
            name: model.name,
            description: model.description,
            provider_id: model.provider_id,
            model_id: model.model_id,
            format: Format::from_string(&model.format)
                .expect(&format!("invalid format: {}", model.format)),
            preset: Preset::from_string(&model.preset)
                .expect(&format!("invalid preset: {}", model.preset)),
            network_parameter: serde_json::from_value(model.network_parameter.clone()).expect(
                &format!("invalid network parameter: {}", model.network_parameter),
            ),
            network_error_retry: model.network_error_retry,
            server_error_retry: model.server_error_retry,
            malformed_output_retry: model.malformed_output_retry,
            cache_heartbeat_interval: model.cache_heartbeat_interval,
            cache_heartbeat_minimal_context: model.cache_heartbeat_minimal_context,
        }
    }
}

#[derive(Clone, Serialize)]
pub struct AsyncToolCallInfo {
    pub async_tool_execution_id: String,
    pub tool_execution_id: String,
    pub agent_id: String,
    pub call_message_id: i64,
    pub tool_name: String,
    pub tool_parameter: String,
}
