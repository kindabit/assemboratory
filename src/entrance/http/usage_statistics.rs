use axum::{Json, extract::State};

use super::common::{HttpError, execute};
use crate::{
    System,
    system::usage_statistics::{
        QueryUsageStatisticsError, UsageStatisticsPage, UsageStatisticsQuery,
    },
};

#[axum::debug_handler]
pub async fn query_usage_statistics(
    State(system): State<System>,
    Json(parameter): Json<UsageStatisticsQuery>,
) -> Result<Json<UsageStatisticsPage>, HttpError> {
    execute(async move {
        system
            .query_usage_statistics(parameter)
            .await
            .map(Json)
            .map_err(|error| match error {
                QueryUsageStatisticsError::InvalidTimeRange
                | QueryUsageStatisticsError::InvalidPage
                | QueryUsageStatisticsError::InvalidPageSize { .. } => {
                    HttpError::bad_request(error)
                }
                QueryUsageStatisticsError::FailToAccessDatabase(_) => HttpError::internal(error),
            })
    })
    .await
}
