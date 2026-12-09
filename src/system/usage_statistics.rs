use sea_orm::{
    ActiveModelTrait,
    ActiveValue::{NotSet, Set},
    ColumnTrait, EntityTrait, FromQueryResult, QueryFilter, QueryOrder, QuerySelect, Select,
    TransactionError,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{service::persistence::entity, system::System, types::ModelResponseUsage};

const DEFAULT_PAGE_SIZE: u32 = 50;
const MAX_PAGE_SIZE: u32 = 200;

fn default_page() -> u32 {
    1
}

fn default_page_size() -> u32 {
    DEFAULT_PAGE_SIZE
}

#[derive(Clone, Debug, Deserialize)]
pub struct UsageStatisticsQuery {
    /// 包含起始时间的 Unix 毫秒时间戳。
    pub start_time: Option<i64>,
    /// 包含结束时间的 Unix 毫秒时间戳。
    pub end_time: Option<i64>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_page_size")]
    pub page_size: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct UsageStatisticsRecord {
    pub id: i64,
    pub created_at: i64,
    pub provider_id: String,
    pub model_id: String,
    pub prompt_tokens: Option<i64>,
    pub cache_hit_tokens: Option<i64>,
    pub cache_miss_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
}

impl From<entity::usage_statistics::Model> for UsageStatisticsRecord {
    fn from(model: entity::usage_statistics::Model) -> Self {
        Self {
            id: model.id,
            created_at: model.created_at,
            provider_id: model.provider_id,
            model_id: model.model_id,
            prompt_tokens: model.prompt_tokens,
            cache_hit_tokens: model.cache_hit_tokens,
            cache_miss_tokens: model.cache_miss_tokens,
            completion_tokens: model.completion_tokens,
            reasoning_tokens: model.reasoning_tokens,
            output_tokens: model.output_tokens,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct UsageStatisticsSummary {
    pub request_count: i64,
    pub prompt_tokens: i64,
    pub cache_hit_tokens: i64,
    pub cache_miss_tokens: i64,
    pub completion_tokens: i64,
    pub reasoning_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct UsageStatisticsPage {
    pub rows: Vec<UsageStatisticsRecord>,
    /// 覆盖全部筛选结果，而不仅是当前页。
    pub summary: UsageStatisticsSummary,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(FromQueryResult)]
struct UsageStatisticsSummaryRow {
    request_count: i64,
    prompt_tokens: Option<i64>,
    cache_hit_tokens: Option<i64>,
    cache_miss_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    reasoning_tokens: Option<i64>,
    output_tokens: Option<i64>,
}

fn filtered_query(parameter: &UsageStatisticsQuery) -> Select<entity::usage_statistics::Entity> {
    let mut query = entity::usage_statistics::Entity::find();
    if let Some(start_time) = parameter.start_time {
        query = query.filter(entity::usage_statistics::Column::CreatedAt.gte(start_time));
    }
    if let Some(end_time) = parameter.end_time {
        query = query.filter(entity::usage_statistics::Column::CreatedAt.lte(end_time));
    }
    if let Some(provider_id) = &parameter.provider_id {
        query = query.filter(entity::usage_statistics::Column::ProviderId.eq(provider_id));
    }
    if let Some(model_id) = &parameter.model_id {
        query = query.filter(entity::usage_statistics::Column::ModelId.eq(model_id));
    }
    query
}

/// 构造一条请求级用量记录。completion 包含全部生成内容，output 只表示非 reasoning 部分。
pub(crate) fn usage_statistics_active_model(
    created_at: i64,
    provider_id: &str,
    model_id: &str,
    usage: &ModelResponseUsage,
) -> entity::usage_statistics::ActiveModel {
    entity::usage_statistics::ActiveModel {
        id: NotSet,
        created_at: Set(created_at),
        provider_id: Set(provider_id.to_owned()),
        model_id: Set(model_id.to_owned()),
        prompt_tokens: Set(Some(i64::from(usage.prompt_tokens))),
        cache_hit_tokens: Set(usage.cache_hit_tokens.map(i64::from)),
        cache_miss_tokens: Set(usage.cache_miss_tokens.map(i64::from)),
        completion_tokens: Set(Some(i64::from(usage.completion_tokens))),
        reasoning_tokens: Set(usage.reasoning_tokens.map(i64::from)),
        output_tokens: Set(usage.output_tokens().map(i64::from)),
    }
}

impl System {
    /// 持久化一次已完成 Provider 请求的用量。
    pub async fn record_usage_statistics(
        &self,
        provider_id: &str,
        model_id: &str,
        usage: &ModelResponseUsage,
    ) -> Result<(), RecordUsageStatisticsError> {
        let created_at = chrono::Utc::now().timestamp_millis();
        let model = usage_statistics_active_model(created_at, provider_id, model_id, usage);
        self.persistence
            .transaction(async |transaction| {
                model.insert(transaction).await?;
                Ok(())
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) | TransactionError::Transaction(error) => {
                    RecordUsageStatisticsError::FailToAccessDatabase(error)
                }
            })
    }

    pub async fn query_usage_statistics(
        &self,
        parameter: UsageStatisticsQuery,
    ) -> Result<UsageStatisticsPage, QueryUsageStatisticsError> {
        if parameter
            .start_time
            .zip(parameter.end_time)
            .is_some_and(|(start, end)| start > end)
        {
            return Err(QueryUsageStatisticsError::InvalidTimeRange);
        }
        if parameter.page == 0 {
            return Err(QueryUsageStatisticsError::InvalidPage);
        }
        if parameter.page_size == 0 || parameter.page_size > MAX_PAGE_SIZE {
            return Err(QueryUsageStatisticsError::InvalidPageSize {
                maximum: MAX_PAGE_SIZE,
            });
        }

        self.persistence
            .transaction(async |transaction| {
                let summary = filtered_query(&parameter)
                    .select_only()
                    .column_as(
                        entity::usage_statistics::Column::Id.count(),
                        "request_count",
                    )
                    .column_as(
                        entity::usage_statistics::Column::PromptTokens.sum(),
                        "prompt_tokens",
                    )
                    .column_as(
                        entity::usage_statistics::Column::CacheHitTokens.sum(),
                        "cache_hit_tokens",
                    )
                    .column_as(
                        entity::usage_statistics::Column::CacheMissTokens.sum(),
                        "cache_miss_tokens",
                    )
                    .column_as(
                        entity::usage_statistics::Column::CompletionTokens.sum(),
                        "completion_tokens",
                    )
                    .column_as(
                        entity::usage_statistics::Column::ReasoningTokens.sum(),
                        "reasoning_tokens",
                    )
                    .column_as(
                        entity::usage_statistics::Column::OutputTokens.sum(),
                        "output_tokens",
                    )
                    .into_model::<UsageStatisticsSummaryRow>()
                    .one(transaction)
                    .await?
                    .expect("an aggregate query without GROUP BY returns one row");
                let total = summary.request_count;
                let summary = UsageStatisticsSummary {
                    request_count: summary.request_count,
                    prompt_tokens: summary.prompt_tokens.unwrap_or(0),
                    cache_hit_tokens: summary.cache_hit_tokens.unwrap_or(0),
                    cache_miss_tokens: summary.cache_miss_tokens.unwrap_or(0),
                    completion_tokens: summary.completion_tokens.unwrap_or(0),
                    reasoning_tokens: summary.reasoning_tokens.unwrap_or(0),
                    output_tokens: summary.output_tokens.unwrap_or(0),
                };
                let offset = u64::from(parameter.page - 1) * u64::from(parameter.page_size);
                let rows = filtered_query(&parameter)
                    .order_by_desc(entity::usage_statistics::Column::Id)
                    .offset(offset)
                    .limit(u64::from(parameter.page_size))
                    .all(transaction)
                    .await?
                    .into_iter()
                    .map(UsageStatisticsRecord::from)
                    .collect();
                Ok(UsageStatisticsPage {
                    rows,
                    summary,
                    total,
                    page: parameter.page,
                    page_size: parameter.page_size,
                })
            })
            .await
            .map_err(|error| match error {
                TransactionError::Connection(error) => {
                    QueryUsageStatisticsError::FailToAccessDatabase(error)
                }
                TransactionError::Transaction(error) => error,
            })
    }
}

#[derive(Error, Debug)]
pub enum RecordUsageStatisticsError {
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[derive(Error, Debug)]
pub enum QueryUsageStatisticsError {
    #[error("start_time must not be later than end_time")]
    InvalidTimeRange,
    #[error("page must be at least 1")]
    InvalidPage,
    #[error("page_size must be between 1 and {maximum}")]
    InvalidPageSize { maximum: u32 },
    #[error(transparent)]
    FailToAccessDatabase(#[from] sea_orm::DbErr),
}

#[cfg(test)]
mod tests {
    use sea_orm::ActiveModelTrait;

    use super::*;

    fn usage(
        prompt_tokens: i32,
        completion_tokens: i32,
        cache_hit_tokens: Option<i32>,
        reasoning_tokens: Option<i32>,
    ) -> ModelResponseUsage {
        ModelResponseUsage {
            prompt_tokens,
            completion_tokens,
            cache_hit_tokens,
            cache_miss_tokens: cache_hit_tokens.map(|hit| prompt_tokens - hit),
            reasoning_tokens,
        }
    }

    fn query() -> UsageStatisticsQuery {
        UsageStatisticsQuery {
            start_time: None,
            end_time: None,
            provider_id: None,
            model_id: None,
            page: 1,
            page_size: 50,
        }
    }

    async fn system_with_usage() -> System {
        let system = System::new("sqlite::memory:").await.unwrap();
        system
            .persistence()
            .transaction(async |transaction| {
                for (created_at, provider, model, usage) in [
                    (100, "a", "x", usage(10, 5, Some(6), Some(2))),
                    (200, "a", "x", usage(20, 10, None, None)),
                    (300, "b", "y", usage(30, 15, Some(0), Some(5))),
                ] {
                    usage_statistics_active_model(created_at, provider, model, &usage)
                        .insert(transaction)
                        .await?;
                }
                Ok::<_, sea_orm::DbErr>(())
            })
            .await
            .unwrap();
        system
    }

    #[tokio::test]
    async fn filters_and_paginates_rows_while_summarizing_all_matches() {
        let system = system_with_usage().await;
        let mut parameter = query();
        parameter.provider_id = Some("a".to_owned());
        parameter.page_size = 1;
        let page = system.query_usage_statistics(parameter).await.unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.summary.request_count, 2);
        assert_eq!(page.summary.prompt_tokens, 30);
        assert_eq!(page.summary.cache_hit_tokens, 6);
        assert_eq!(page.summary.cache_miss_tokens, 4);
        assert_eq!(page.summary.completion_tokens, 15);
        assert_eq!(page.summary.reasoning_tokens, 2);
        assert_eq!(page.summary.output_tokens, 3);
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].created_at, 200);
        assert_eq!(page.rows[0].output_tokens, None);

        let mut parameter = query();
        parameter.start_time = Some(150);
        parameter.end_time = Some(250);
        let page = system.query_usage_statistics(parameter).await.unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].created_at, 200);

        let mut parameter = query();
        parameter.provider_id = Some("b".to_owned());
        parameter.model_id = Some("y".to_owned());
        let page = system.query_usage_statistics(parameter).await.unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.summary.prompt_tokens, 30);
        assert_eq!(page.summary.output_tokens, 10);

        let mut parameter = query();
        parameter.provider_id = Some("missing".to_owned());
        let page = system.query_usage_statistics(parameter).await.unwrap();
        assert_eq!(page.total, 0);
        assert!(page.rows.is_empty());
        assert_eq!(page.summary.request_count, 0);
        assert_eq!(page.summary.prompt_tokens, 0);
    }

    #[tokio::test]
    async fn rejects_invalid_ranges_and_pagination() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let mut parameter = query();
        parameter.start_time = Some(2);
        parameter.end_time = Some(1);
        assert!(matches!(
            system.query_usage_statistics(parameter).await,
            Err(QueryUsageStatisticsError::InvalidTimeRange)
        ));
        let mut parameter = query();
        parameter.page = 0;
        assert!(matches!(
            system.query_usage_statistics(parameter).await,
            Err(QueryUsageStatisticsError::InvalidPage)
        ));
        for page_size in [0, MAX_PAGE_SIZE + 1] {
            let mut parameter = query();
            parameter.page_size = page_size;
            assert!(matches!(
                system.query_usage_statistics(parameter).await,
                Err(QueryUsageStatisticsError::InvalidPageSize { .. })
            ));
        }
    }
}
