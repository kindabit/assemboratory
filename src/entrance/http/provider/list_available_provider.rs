use axum::{Json, extract::State};

use crate::{System, service::provider_store::types::Provider};

#[axum::debug_handler]
pub async fn list_available_providers(State(system): State<System>) -> Json<Vec<Provider>> {
    Json(system.list_available_providers())
}
