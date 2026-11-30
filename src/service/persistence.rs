pub mod entity;
pub mod derived;

use std::{str::FromStr, time::Duration};

use sea_orm::{
    DatabaseConnection, DatabaseTransaction, SqlxSqliteConnector, TransactionError,
    sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use thiserror::Error;

#[derive(Clone)]
pub struct Persistence {
    db: DatabaseConnection,
}

impl Persistence {
    pub async fn transaction<F, T, E>(&self, callback: F) -> Result<T, TransactionError<E>>
    where
        F: for<'c> AsyncFnOnce(&'c DatabaseTransaction) -> Result<T, E> + Send,
        T: Send,
        E: std::fmt::Display + std::fmt::Debug + Send,
    {
        self.db.transaction_async(callback).await
    }

    /// 关闭底层连接池，并等待已借出的连接归还。
    pub async fn close(&self) -> Result<(), sea_orm::DbErr> {
        self.db.close_by_ref().await
    }
}

pub async fn create_persistence(database_url: &str) -> Result<Persistence, CreateHandleError> {
    let options = SqliteConnectOptions::from_str(database_url)
        .map_err(CreateHandleError::InvalidDatabaseUrl)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(30));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(CreateHandleError::FailToConnect)?;
    let db = SqlxSqliteConnector::from_sqlx_sqlite_pool(pool);

    db.get_schema_registry("assemboratory::service::persistence::entity::*")
        .sync(&db)
        .await
        .map_err(CreateHandleError::FailToSyncSchema)?;

    Ok(Persistence { db })
}

#[derive(Error, Debug)]
pub enum CreateHandleError {
    #[error(transparent)]
    InvalidDatabaseUrl(sea_orm::sqlx::Error),
    #[error(transparent)]
    FailToConnect(sea_orm::sqlx::Error),
    #[error(transparent)]
    FailToSyncSchema(sea_orm::DbErr),
}
