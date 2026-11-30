use std::range::Range;

use sea_orm::{
    ConnectionTrait, DbBackend, EntityTrait, FromQueryResult, Statement, TransactionError,
};
use thiserror::Error;

use crate::{
    service::persistence::entity,
    system::{System, SystemShuttingDown},
};

#[derive(FromQueryResult)]
struct MediaRange {
    media_size: i64,
    blob: Vec<u8>,
}

async fn query_media_range<C>(
    connection: &C,
    table: &str,
    media_id: &str,
    range: &Range<u64>,
) -> Result<Option<MediaRange>, sea_orm::DbErr>
where
    C: ConnectionTrait,
{
    // SQLite 的 substr 从 1 开始计数。超出 i64 的区间必然无效，截断后的查询只用于读取媒体大小。
    let start = i64::try_from(range.start.saturating_add(1)).unwrap_or(i64::MAX);
    let length = i64::try_from(range.end.saturating_sub(range.start)).unwrap_or(i64::MAX);
    let statement = Statement::from_sql_and_values(
        DbBackend::Sqlite,
        format!(
            "SELECT length(blob) AS media_size, substr(blob, ?, ?) AS blob FROM {table} WHERE id = ?"
        ),
        [start.into(), length.into(), media_id.into()],
    );
    MediaRange::find_by_statement(statement)
        .one(connection)
        .await
}

impl System {
    /// 获取指定媒体文件的指定范围的二进制数据
    ///
    /// 由于消息被从 inbox 迁移进 message 时不会改变 id ，因此同一个 id 既可以用于查询 agent_message_media 表，又可以用于查询 agent_inbox_media 表
    pub async fn get_media(
        &self,
        media_id: &str,
        range: Range<u64>,
    ) -> Result<Vec<u8>, GetMediaError> {
        self.shutdown_guard()?;
        let media_id = media_id.to_owned();
        let media = self
            .persistence
            .transaction(async |transaction| {
                if let Some(media) = query_media_range(
                    transaction,
                    "agent_message_media",
                    media_id.as_str(),
                    &range,
                )
                .await?
                {
                    return Ok(Some(media));
                }

                query_media_range(transaction, "agent_inbox_media", media_id.as_str(), &range).await
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    GetMediaError::FailToAccessDatabase(error)
                }
            })?
            .ok_or(GetMediaError::MediaNotFound { media_id })?;

        // SQLite length(blob) 的返回值是非负整数。
        let media_size = media.media_size as u64;
        if range.start > range.end || range.end > media_size {
            return Err(GetMediaError::InvalidRange {
                start: range.start,
                end: range.end,
                media_size,
            });
        }
        Ok(media.blob)
    }

    /// 获取指定媒体文件的预览的二进制数据
    pub async fn get_preview(&self, media_id: &str) -> Result<Option<Vec<u8>>, GetPreviewError> {
        self.shutdown_guard()?;
        let media_id = media_id.to_owned();
        let preview = self
            .persistence
            .transaction(async |transaction| {
                if let Some(media) =
                    entity::agent_message_media::Entity::find_by_id(media_id.as_str())
                        .one(transaction)
                        .await?
                {
                    return Ok(Some(media.preview_blob));
                }

                let preview = entity::agent_inbox_media::Entity::find_by_id(media_id.as_str())
                    .one(transaction)
                    .await?
                    .map(|media| media.preview_blob);
                Ok(preview)
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    GetPreviewError::FailToAccessDatabase(error)
                }
            })?
            .ok_or(GetPreviewError::MediaNotFound { media_id })?;
        Ok(preview)
    }
}

#[derive(Error, Debug)]
pub enum GetMediaError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error("media {media_id} does not exist")]
    MediaNotFound { media_id: String },
    #[error("invalid range {start}..{end} for media of size {media_size}")]
    InvalidRange {
        start: u64,
        end: u64,
        media_size: u64,
    },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum GetPreviewError {
    #[error(transparent)]
    ShuttingDown(#[from] SystemShuttingDown),
    #[error("media {media_id} does not exist")]
    MediaNotFound { media_id: String },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use std::range::Range;

    use sea_orm::{
        ActiveModelTrait,
        ActiveValue::{NotSet, Set},
    };

    use super::{GetMediaError, GetPreviewError};
    use crate::{
        service::{
            agent_actor::AgentActorState,
            persistence::entity,
            provider_store::types::{Format, Preset},
        },
        system::System,
    };

    fn range(start: u64, end: u64) -> Range<u64> {
        (start..end).into()
    }

    async fn system_with_media() -> (tempfile::TempDir, System) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join("blob.sqlite")
            .to_string_lossy()
            .replace('\\', "/");
        let system = System::new(&format!("sqlite://{path}?mode=rwc"))
            .await
            .unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                entity::agent::ActiveModel {
                    id: Set("agent".to_owned()),
                    name: Set("test agent".to_owned()),
                    provider_id: Set("unused".to_owned()),
                    model_id: Set("unused".to_owned()),
                    format: Set(Format::OpenAIChatCompletions.to_string()),
                    preset: Set(Preset::Off.to_string()),
                    network_parameter: Set(serde_json::json!({
                        "connection_timeout": 1000,
                        "streaming_first_token_timeout": 1000,
                        "streaming_sse_timeout": 1000,
                        "non_streaming_response_timeout": 1000
                    })),
                    key_ref: Set("unused".to_owned()),
                    actor_running: Set(false),
                    archived: Set(false),
                    actor_state: Set(AgentActorState::NoActor.to_string()),
                    error: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await?;

                let message = entity::agent_message::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    message_type: Set("User".to_owned()),
                    text: Set(None),
                    tool_call_id: Set(None),
                    tool_name: Set(None),
                    tool_arguments: Set(None),
                    async_tool_execution_id: Set(None),
                    created_at: Set(0),
                }
                .insert(transaction)
                .await?;
                entity::agent_message_media::ActiveModel {
                    id: Set("message-media".to_owned()),
                    message_id: Set(message.id),
                    position: Set(0),
                    mime: Set("application/octet-stream".to_owned()),
                    blob: Set(vec![0, 1, 2, 3, 4, 5]),
                    preview_blob: Set(Some(vec![9, 8])),
                }
                .insert(transaction)
                .await?;

                let inbox = entity::agent_inbox::ActiveModel {
                    id: NotSet,
                    agent_id: Set("agent".to_owned()),
                    message_type: Set("User".to_owned()),
                    text: Set(None),
                    created_at: Set(1),
                }
                .insert(transaction)
                .await?;
                entity::agent_inbox_media::ActiveModel {
                    id: Set("inbox-media".to_owned()),
                    inbox_id: Set(inbox.id),
                    position: Set(0),
                    mime: Set("application/octet-stream".to_owned()),
                    blob: Set(vec![10, 11, 12]),
                    preview_blob: Set(None),
                }
                .insert(transaction)
                .await?;
                Ok::<_, sea_orm::DbErr>(())
            })
            .await
            .unwrap();
        (directory, system)
    }

    #[tokio::test]
    async fn reads_media_ranges_and_previews_from_both_tables() {
        let (_directory, system) = system_with_media().await;

        assert_eq!(
            system
                .get_media("message-media", range(1, 4))
                .await
                .unwrap(),
            vec![1, 2, 3]
        );
        assert_eq!(
            system
                .get_media("message-media", range(0, 6))
                .await
                .unwrap(),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert!(
            system
                .get_media("message-media", range(6, 6))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            system.get_media("inbox-media", range(0, 3)).await.unwrap(),
            vec![10, 11, 12]
        );
        assert_eq!(
            system.get_preview("message-media").await.unwrap(),
            Some(vec![9, 8])
        );
        assert_eq!(system.get_preview("inbox-media").await.unwrap(), None);
    }

    #[tokio::test]
    async fn rejects_invalid_ranges_and_missing_media() {
        let (_directory, system) = system_with_media().await;

        assert!(matches!(
            system.get_media("message-media", range(5, 4)).await,
            Err(GetMediaError::InvalidRange {
                start: 5,
                end: 4,
                media_size: 6
            })
        ));
        assert!(matches!(
            system.get_media("message-media", range(0, 7)).await,
            Err(GetMediaError::InvalidRange {
                start: 0,
                end: 7,
                media_size: 6
            })
        ));
        assert!(matches!(
            system
                .get_media("message-media", range(u64::MAX - 1, u64::MAX))
                .await,
            Err(GetMediaError::InvalidRange {
                start,
                end,
                media_size: 6
            }) if start == u64::MAX - 1 && end == u64::MAX
        ));
        assert!(matches!(
            system.get_media("missing", range(0, 0)).await,
            Err(GetMediaError::MediaNotFound { media_id }) if media_id == "missing"
        ));
        assert!(matches!(
            system.get_preview("missing").await,
            Err(GetPreviewError::MediaNotFound { media_id }) if media_id == "missing"
        ));
    }
}
