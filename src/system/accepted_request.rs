use sea_orm::{ActiveValue::Set, EntityTrait, TransactionError, TryInsertResult};
use thiserror::Error;

use crate::{
    service::persistence::entity,
    system::{System, SystemShuttingDown},
};

impl System {
    /// 注册一个请求
    ///
    /// 若该请求未被记录过则正常注册，否则返回错误
    pub async fn register_request(
        &self,
        request_id: &str,
        operation: &str,
    ) -> Result<(), RegisterRequestError> {
        self.shutdown_guard()?;
        let request_id = request_id.to_owned();
        let operation = operation.to_owned();
        let created_at = chrono::Utc::now().timestamp_millis();

        self.persistence
            .transaction(async |transaction| {
                let result = entity::accepted_request::Entity::insert(
                    entity::accepted_request::ActiveModel {
                        request_id: Set(request_id),
                        operation: Set(operation),
                        created_at: Set(created_at),
                    },
                )
                .on_conflict_do_nothing()
                .exec(transaction)
                .await?;

                match result {
                    TryInsertResult::Inserted(_) => Ok(()),
                    TryInsertResult::Conflicted => Err(RegisterRequestError::DuplicatedRequest),
                    TryInsertResult::Empty => unreachable!("single request insert cannot be empty"),
                }
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    RegisterRequestError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }
}

#[derive(Error, Debug)]
pub enum RegisterRequestError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error("duplicated request")]
    DuplicatedRequest,
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use sea_orm::EntityTrait;

    use super::RegisterRequestError;
    use crate::{service::persistence::entity, system::System};

    #[tokio::test]
    async fn register_request_rejects_duplicate_without_overwriting_it() {
        let system = System::new("sqlite::memory:").await.unwrap();

        system
            .register_request("request", "create_agent")
            .await
            .unwrap();
        assert!(matches!(
            system.register_request("request", "delete_agent").await,
            Err(RegisterRequestError::DuplicatedRequest)
        ));
        system
            .register_request("another_request", "delete_agent")
            .await
            .unwrap();

        let requests = system
            .persistence()
            .transaction(async |transaction| {
                entity::accepted_request::Entity::find()
                    .all(transaction)
                    .await
            })
            .await
            .unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].request_id, "request");
        assert_eq!(requests[0].operation, "create_agent");
        assert_eq!(requests[1].request_id, "another_request");
        assert_eq!(requests[1].operation, "delete_agent");
    }
}
