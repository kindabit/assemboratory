use axum::{Json, extract::State};
use serde::Deserialize;

use super::common::{HttpError, execute};
use crate::{
    System,
    system::server_directory::{DirectoryListing, ListServerDirectoryError},
};

#[derive(Deserialize)]
pub struct ListServerDirectoryRequest {
    path: Option<String>,
}

#[axum::debug_handler]
pub async fn list_server_directory(
    State(system): State<System>,
    Json(request): Json<ListServerDirectoryRequest>,
) -> Result<Json<DirectoryListing>, HttpError> {
    execute(async move {
        system
            .list_server_directory(request.path.as_deref())
            .await
            .map(Json)
            .map_err(|error| match error {
                ListServerDirectoryError::FailToReadDirectory { .. } => HttpError::internal(error),
                _ => HttpError::bad_request(error),
            })
    })
    .await
}
