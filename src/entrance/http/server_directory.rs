use axum::{Json, extract::State};
use serde::Deserialize;

use super::common::{HttpError, execute};
use crate::{
    System,
    system::server_directory::{
        DirectoryListing, ListServerDirectoryError, ReadServerFileError, ServerFile,
        WriteServerFileError,
    },
};

#[derive(Deserialize)]
pub struct ListServerDirectoryRequest {
    path: Option<String>,
}

#[derive(Deserialize)]
pub struct ReadServerFileRequest {
    path: String,
}

#[derive(Deserialize)]
pub struct WriteServerFileRequest {
    path: String,
    content: String,
    expected_hash: String,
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

#[axum::debug_handler]
pub async fn read_server_file(
    State(system): State<System>,
    Json(request): Json<ReadServerFileRequest>,
) -> Result<Json<ServerFile>, HttpError> {
    execute(async move {
        system
            .read_server_file(&request.path)
            .await
            .map(Json)
            .map_err(|error| match error {
                ReadServerFileError::FailToInspectFile { .. }
                | ReadServerFileError::FailToReadFile { .. } => HttpError::internal(error),
                _ => HttpError::bad_request(error),
            })
    })
    .await
}

#[axum::debug_handler]
pub async fn write_server_file(
    State(system): State<System>,
    Json(request): Json<WriteServerFileRequest>,
) -> Result<Json<ServerFile>, HttpError> {
    execute(async move {
        system
            .write_server_file(&request.path, &request.content, &request.expected_hash)
            .await
            .map(Json)
            .map_err(|error| match error {
                WriteServerFileError::FailToInspectFile { .. }
                | WriteServerFileError::FailToReadFile { .. }
                | WriteServerFileError::FailToWriteFile { .. } => HttpError::internal(error),
                _ => HttpError::bad_request(error),
            })
    })
    .await
}
