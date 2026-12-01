use axum::{Json, extract::State};

use super::super::common::{HttpError, execute};
use crate::{System, service::persistence::derived::AgentSanitized};

#[axum::debug_handler]
pub async fn list_agents(
    State(system): State<System>,
) -> Result<Json<Vec<AgentSanitized>>, HttpError> {
    execute(async move {
        system
            .list_agents()
            .await
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
