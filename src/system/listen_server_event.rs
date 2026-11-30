use sea_orm::{EntityTrait, QueryOrder, TransactionError};
use thiserror::Error;
use tokio::sync::broadcast;

use crate::{
    service::{
        persistence::{derived::AgentSanitized, entity},
        server_event_hub::ServerEvent,
    },
    system::{System, SystemShuttingDown},
};

impl System {
    /// 订阅服务器事件
    pub async fn listen_server_event(
        &self,
    ) -> Result<broadcast::Receiver<ServerEvent>, ListenServerEventError> {
        self.shutdown_guard()?;
        Ok(self.server_event_hub.subscribe())
    }

    /// 获取所有 Agent
    pub async fn list_agents(&self) -> Result<Vec<AgentSanitized>, ListAgentsError> {
        self.shutdown_guard()?;
        let models = self
            .persistence
            .transaction(async |transaction| {
                entity::agent::Entity::find()
                    .order_by_desc(entity::agent::Column::CreatedAt)
                    .all(transaction)
                    .await
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    ListAgentsError::FailToAccessDatabase(error)
                }
            })?;
        Ok(models.into_iter().map(AgentSanitized::from).collect())
    }
}

#[derive(Error, Debug)]
pub enum ListenServerEventError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
}

#[derive(Error, Debug)]
pub enum ListAgentsError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::TryRecvError;

    use crate::{service::server_event_hub::ServerEvent, system::System};

    #[tokio::test]
    async fn subscribing_does_not_emit_an_initial_agent_list() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("listen_server_event.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        let url = format!("sqlite://{path}?mode=rwc");
        let system = System::new(&url).await.unwrap();

        let mut receiver = system.listen_server_event().await.unwrap();
        assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
        assert!(system.list_agents().await.unwrap().is_empty());

        system.server_event_hub().publish(ServerEvent::Shutdown);
        assert!(matches!(receiver.try_recv(), Ok(ServerEvent::Shutdown)));
    }
}
