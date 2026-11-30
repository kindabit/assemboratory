use crate::{service::provider_store::types::Provider, system::System};

impl System {
    pub fn list_available_providers(&self) -> Vec<Provider> {
        self.provider_store.providers().to_vec()
    }
}
