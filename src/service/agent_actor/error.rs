use sea_orm::{DbErr, TransactionError};
use thiserror::Error;

use crate::service::{
    agent_event_hub::PublishError, async_tool_supervisor::AcceptAsyncToolCallError,
    tool_store::InteractionError,
};

pub(super) fn panic_payload_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

#[derive(Error, Debug)]
pub(super) enum ActorFatalError {
    #[error(transparent)]
    FailToAccessDatabase(#[from] DbErr),
    #[error(transparent)]
    FailToPublishAgentEvent(#[from] PublishError),
    #[error(transparent)]
    FailToAcceptAsyncTool(#[from] AcceptAsyncToolCallError),
    #[error(transparent)]
    FailToInteract(#[from] InteractionError),
    #[error("agent {0} does not exist")]
    AgentNotFound(String),
    #[error("agent {0} is archived")]
    AgentArchived(String),
    #[error("agent command queue {0} does not exist")]
    AgentCommandQueueNotFound(String),
    #[error("actor invariant violated: {0}")]
    InvariantViolated(String),
}

pub(super) fn flatten_transaction<T>(
    result: Result<T, TransactionError<ActorFatalError>>,
) -> Result<T, ActorFatalError> {
    match result {
        Ok(value) => Ok(value),
        Err(TransactionError::Connection(error)) => Err(error.into()),
        Err(TransactionError::Transaction(error)) => Err(error),
    }
}
