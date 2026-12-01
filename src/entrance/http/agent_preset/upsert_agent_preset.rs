use axum::{Extension, Json, extract::State};

use super::super::common::{HttpError, RequestId, execute_mutation};
use crate::{
    System, service::persistence::derived::AgentPresetSanitized,
    system::agent_preset::UpsertAgentPresetParameter,
};

#[axum::debug_handler]
pub async fn upsert_agent_preset(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    Json(parameter): Json<UpsertAgentPresetParameter>,
) -> Result<Json<AgentPresetSanitized>, HttpError> {
    execute_mutation(
        system,
        request_id.0,
        "upsert_agent_preset",
        move |system| async move {
            system
                .upsert_agent_preset(parameter)
                .await
                .map(Json)
                .map_err(HttpError::internal)
        },
    )
    .await
}
