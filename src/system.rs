pub mod agent_preset;
pub mod agent;

use thiserror::Error;
use tokio::sync::Mutex;

use crate::service::{
    persistence::{self, PersistenceHandle}, provider_store::{self, ProviderStore}, tool_store::{self, ToolStore},
};

pub struct System {
    /// 确保 secret_store 模块内的函数调用与相关的数据库事务按正确顺序发生
    secret_store_transaction_lock: Mutex<()>,
    persistence: PersistenceHandle,
    tool_store: ToolStore,
    provider_store: ProviderStore,
}

impl System {
    pub async fn new(database_url: &str) -> Result<Self, NewError> {
        Ok(Self {
            secret_store_transaction_lock: Mutex::new(()),
            persistence: persistence::create_handle(database_url)
                .await
                .map_err(NewError::FailToCreatePersistenceHandle)?,
            tool_store: tool_store::create_tool_store(),
            provider_store: provider_store::create_provider_store(),
        })
    }
}

#[derive(Error, Debug)]
pub enum NewError {
    #[error(transparent)]
    FailToCreatePersistenceHandle(persistence::CreateHandleError),
}
