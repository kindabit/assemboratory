use thiserror::Error;

use crate::{
    service::provider_store::types::Provider,
    system::{System, SystemShuttingDown},
};

impl System {
    pub fn list_available_providers(&self) -> Result<Vec<Provider>, ListAvailableProvidersError> {
        self.shutdown_guard()?;
        Ok(self.provider_store.providers().to_vec())
    }
}

#[derive(Error, Debug)]
pub enum ListAvailableProvidersError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
}
