use thiserror::Error;
use tokio::task::spawn_blocking;

const SERVICE_NAME: &str = "assemboratory";

pub async fn set(reference: &str, key: &str) -> Result<(), SetError> {
    let reference = reference.to_owned();
    let key = key.to_owned();
    spawn_blocking(move || {
        keyring::Entry::new(SERVICE_NAME, &reference)
            .map_err(SetError::FailToCreateEntry)?
            .set_password(&key)
            .map_err(SetError::FailToSetPassword)
    })
    .await
    .map_err(SetError::FailToJoin)?
}

pub async fn get(reference: &str) -> Result<String, GetError> {
    let reference = reference.to_owned();
    Ok(spawn_blocking(move || {
        keyring::Entry::new(SERVICE_NAME, &reference)
            .map_err(GetError::FailToCreateEntry)?
            .get_password()
            .map_err(GetError::FailToGetPassword)
    })
    .await
    .map_err(GetError::FailToJoin)??)
}

pub async fn delete(reference: &str) -> Result<(), DeleteError> {
    let reference = reference.to_owned();
    Ok(spawn_blocking(move || {
        keyring::Entry::new(SERVICE_NAME, &reference)
            .map_err(DeleteError::FailToCreateEntry)?
            .delete_credential()
            .map_err(DeleteError::FailToDeleteCredential)
    })
    .await
    .map_err(DeleteError::FailToJoin)??)
}

#[derive(Error, Debug)]
pub enum SetError {
    #[error(transparent)]
    FailToCreateEntry(keyring::Error),
    #[error(transparent)]
    FailToSetPassword(keyring::Error),
    #[error(transparent)]
    FailToJoin(tokio::task::JoinError),
}

#[derive(Error, Debug)]
pub enum GetError {
    #[error(transparent)]
    FailToCreateEntry(keyring::Error),
    #[error(transparent)]
    FailToGetPassword(keyring::Error),
    #[error(transparent)]
    FailToJoin(tokio::task::JoinError),
}

#[derive(Error, Debug)]
pub enum DeleteError {
    #[error(transparent)]
    FailToCreateEntry(keyring::Error),
    #[error(transparent)]
    FailToDeleteCredential(keyring::Error),
    #[error(transparent)]
    FailToJoin(tokio::task::JoinError),
}
