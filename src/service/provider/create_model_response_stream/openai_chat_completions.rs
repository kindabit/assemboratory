use std::time::Duration;

use crate::{
    service::{
        provider::{
            CreateStreamRequestError,
            ModelResponseStream,
            create_model_response_stream::{
                build_request_headers,
                create_http_client,
                send_request
            }
        },
        provider_store::types::{
            Format,
            Model,
            Preset,
            Provider
        },
        tool_store::ToolStore
    },
    types::{
        AbstractMessage,
        NetworkParameter
    }
};

mod build_request_body;
mod parse_response;
mod parse_response_stream;

pub(super) async fn request_stream(
    provider: &Provider,
    model: &Model,
    preset: Preset,
    tool_store: &ToolStore,
    key: &str,
    messages: Vec<AbstractMessage>,
    network_parameter: &NetworkParameter,
) -> Result<ModelResponseStream, CreateStreamRequestError> {
    let http = create_http_client(network_parameter)?;
    let body =
        build_request_body::build_request_body(model, tool_store, messages, true, preset)?;
    let format = Format::OpenAIChatCompletions;
    let endpoint = provider.get_endpoint(format).ok_or_else(|| {
        CreateStreamRequestError::MissingEndpoint {
            provider_id: provider.id().to_owned(),
            format,
        }
    })?;
    let headers = build_request_headers(provider, key)?;
    let response = tokio::time::timeout(
        Duration::from_millis(network_parameter.streaming_first_token_timeout),
        send_request(&http, endpoint, headers, &body),
    )
    .await
    .map_err(|_| CreateStreamRequestError::RequestTimeout)??;

    parse_response_stream::parse_response_stream(model, response, network_parameter).await
}
