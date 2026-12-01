use axum::{
    Extension,
    extract::{Multipart, State},
    http::StatusCode,
};

use super::common::{HttpError, RequestId, execute_mutation};
use crate::{
    System,
    system::message_agent::MessageAgentError,
    types::{AbstractMedia, AbstractUserMessage},
};

/// multipart 字段：
/// - `agent_id`、`text`：文本字段。
/// - `media`：可重复的文件字段，part 的 Content-Type 作为媒体 MIME。
/// - `preview`：可选文件字段，归属于它之前最近的 `media`。
#[axum::debug_handler]
pub async fn message_agent(
    State(system): State<System>,
    Extension(request_id): Extension<RequestId>,
    mut multipart: Multipart,
) -> Result<StatusCode, HttpError> {
    let mut agent_id = None;
    let mut text = None;
    let mut media_list = Vec::new();
    let mut previews = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(HttpError::bad_request)?
    {
        let name = field
            .name()
            .ok_or_else(|| HttpError::bad_request("multipart field name is required"))?
            .to_owned();
        match name.as_str() {
            "agent_id" => {
                let value = field.text().await.map_err(HttpError::bad_request)?;
                if agent_id.replace(value).is_some() {
                    return Err(HttpError::bad_request("duplicate agent_id field"));
                }
            }
            "text" => {
                let value = field.text().await.map_err(HttpError::bad_request)?;
                if text.replace(value).is_some() {
                    return Err(HttpError::bad_request("duplicate text field"));
                }
            }
            "media" => {
                let mime = field
                    .content_type()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "application/octet-stream".to_owned());
                let blob = field.bytes().await.map_err(HttpError::bad_request)?;
                media_list.push(AbstractMedia {
                    mime,
                    blob: blob.to_vec(),
                });
                previews.push(None);
            }
            "preview" => {
                let preview = field.bytes().await.map_err(HttpError::bad_request)?;
                let Some(slot) = previews.last_mut() else {
                    return Err(HttpError::bad_request(
                        "preview field must follow a media field",
                    ));
                };
                if slot.replace(preview.to_vec()).is_some() {
                    return Err(HttpError::bad_request(
                        "multiple preview fields for the same media",
                    ));
                }
            }
            _ => {
                return Err(HttpError::bad_request(format!(
                    "unsupported multipart field {name:?}"
                )));
            }
        }
    }

    let agent_id =
        agent_id.ok_or_else(|| HttpError::bad_request("missing multipart field agent_id"))?;
    let text = text.ok_or_else(|| HttpError::bad_request("missing multipart field text"))?;
    execute_mutation(
        system,
        request_id.0,
        "message_agent",
        move |system| async move {
            system
                .message_agent(
                    &agent_id,
                    AbstractUserMessage { text, media_list },
                    previews,
                )
                .await
                .map(|()| StatusCode::NO_CONTENT)
                .map_err(|error| match error {
                    MessageAgentError::InvalidInputModality(_) => HttpError::bad_request(error),
                    _ => HttpError::internal(error),
                })
        },
    )
    .await
}
