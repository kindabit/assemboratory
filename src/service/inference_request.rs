use thiserror::Error;

use crate::{
    service::{
        persistence::entity,
        provider::RequestParameterBundle,
        provider_store::{
            ProviderStore,
            types::{Format, Preset},
        },
        secret_store,
        tool_store::ToolSpec,
    },
    types::{
        AbstractCotMessage, AbstractMedia, AbstractMessage, AbstractMessageType,
        AbstractOutputMessage, AbstractSystemMessage, AbstractToolCallMessage,
        AbstractToolResultMessage, AbstractUserMessage, NetworkParameter,
    },
};

#[derive(Error, Debug)]
pub(crate) enum CreateRequestParameterBundleError {
    #[error("{0}")]
    InvalidParameter(String),
    #[error("failed to get provider API key: {0}")]
    FailToGetKey(#[from] secret_store::GetError),
    #[error("invalid initial_tools: {0}")]
    InvalidInitialTools(serde_json::Error),
}

/// 将 Agent 配置和持久化历史装配为 Provider 所需的参数，不执行任何推理请求。
pub(crate) async fn create_request_parameter_bundle(
    agent: entity::agent::Model,
    messages: Vec<(
        entity::agent_message::Model,
        Vec<entity::agent_message_media::Model>,
    )>,
    provider_store: &ProviderStore,
    max_tokens: Option<u32>,
) -> Result<RequestParameterBundle, CreateRequestParameterBundleError> {
    let format = Format::from_string(&agent.format).ok_or_else(|| {
        CreateRequestParameterBundleError::InvalidParameter(format!(
            "invalid provider format: {}",
            agent.format
        ))
    })?;
    let preset = Preset::from_string(&agent.preset).ok_or_else(|| {
        CreateRequestParameterBundleError::InvalidParameter(format!(
            "invalid provider preset: {}",
            agent.preset
        ))
    })?;
    let network_parameter: NetworkParameter =
        serde_json::from_value(agent.network_parameter.clone()).map_err(|error| {
            CreateRequestParameterBundleError::InvalidParameter(format!(
                "invalid network parameter {}: {error}",
                agent.network_parameter
            ))
        })?;
    provider_store
        .validate_quad(&agent.provider_id, &agent.model_id, format, preset)
        .map_err(|error| {
            CreateRequestParameterBundleError::InvalidParameter(format!(
                "invalid agent provider configuration: {error}"
            ))
        })?;
    let messages = messages
        .into_iter()
        .map(|(message, media)| abstract_message_from_persistence(message, media))
        .collect::<Result<Vec<_>, _>>()
        .map_err(CreateRequestParameterBundleError::InvalidParameter)?;
    let key = secret_store::get(&agent.key_ref).await?;
    let tools = serde_json::from_value::<Vec<ToolSpec>>(agent.initial_tools.clone())
        .map_err(CreateRequestParameterBundleError::InvalidInitialTools)?;

    Ok(RequestParameterBundle {
        provider_id: agent.provider_id,
        session_id: agent.session_id,
        model_id: agent.model_id,
        format,
        preset,
        key,
        messages,
        tools,
        network_parameter,
        max_tokens,
    })
}

fn abstract_message_from_persistence(
    message: entity::agent_message::Model,
    media: Vec<entity::agent_message_media::Model>,
) -> Result<AbstractMessage, String> {
    let message_type = AbstractMessageType::from_string(&message.message_type)
        .ok_or_else(|| format!("unknown message type: {}", message.message_type))?;
    if !matches!(
        message_type,
        AbstractMessageType::User | AbstractMessageType::ToolResult
    ) && !media.is_empty()
    {
        return Err(format!(
            "message {} of type {} unexpectedly contains media",
            message.id, message.message_type
        ));
    }
    let media_list = media
        .into_iter()
        .map(|media| AbstractMedia {
            mime: media.mime,
            blob: media.blob,
        })
        .collect();

    match message_type {
        AbstractMessageType::System => Ok(AbstractMessage::System(AbstractSystemMessage {
            text: message.text.unwrap_or_default(),
        })),
        AbstractMessageType::User => Ok(AbstractMessage::User(AbstractUserMessage {
            text: message.text.unwrap_or_default(),
            media_list,
        })),
        AbstractMessageType::Cot => Ok(AbstractMessage::Cot(AbstractCotMessage {
            text: required_field(message.text, "text", message.id)?,
        })),
        AbstractMessageType::Output => Ok(AbstractMessage::Output(AbstractOutputMessage {
            text: required_field(message.text, "text", message.id)?,
        })),
        AbstractMessageType::ToolCall => Ok(AbstractMessage::ToolCall(AbstractToolCallMessage {
            id: required_field(message.tool_call_id, "tool_call_id", message.id)?,
            name: required_field(message.tool_name, "tool_name", message.id)?,
            arguments: required_field(message.tool_arguments, "tool_arguments", message.id)?,
        })),
        AbstractMessageType::ToolResult => {
            Ok(AbstractMessage::ToolResult(AbstractToolResultMessage {
                id: required_field(message.tool_call_id, "tool_call_id", message.id)?,
                text: message.text.unwrap_or_default(),
                media_list,
            }))
        }
    }
}

fn required_field(value: Option<String>, field: &str, message_id: i64) -> Result<String, String> {
    value.ok_or_else(|| format!("message {message_id} is missing {field}"))
}
