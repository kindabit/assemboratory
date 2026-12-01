use axum::{Json, extract::State};

use super::super::common::{HttpError, execute};
use crate::{System, service::provider_store::types::Provider};

#[axum::debug_handler]
pub async fn list_available_providers(
    State(system): State<System>,
) -> Result<Json<Vec<Provider>>, HttpError> {
    execute(async move {
        system
            .list_available_providers()
            .map(Json)
            .map_err(HttpError::internal)
    })
    .await
}
