use serde::Serialize;

use crate::{
    service::{
        agent_actor::AgentActorState,
        persistence::entity,
        provider_store::types::{Format, Preset},
    },
    types::NetworkParameter,
};

#[derive(Clone, Serialize)]
pub struct AgentSanitized {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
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
            name: model.name,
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
        }
    }
}
