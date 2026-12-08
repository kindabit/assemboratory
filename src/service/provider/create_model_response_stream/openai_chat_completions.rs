use std::time::Duration;

use crate::service::{
    provider::{
        CreateStreamRequestError, ModelResponseStream, RequestParameterBundle,
        create_model_response_stream::{build_request_headers, create_http_client, send_request},
    },
    provider_store::types::{Format, Model, Provider},
    tool_store::ToolStore,
};

mod build_request_body;
mod compat;
mod parse_response;
mod parse_response_stream;

pub(super) async fn request_stream(
    provider: &Provider,
    model: &Model,
    tool_store: &ToolStore,
    parameter: RequestParameterBundle,
) -> Result<ModelResponseStream, CreateStreamRequestError> {
    let RequestParameterBundle {
        preset,
        key,
        messages,
        network_parameter,
        max_tokens,
        ..
    } = parameter;
    let http = create_http_client(&network_parameter)?;
    let mut body = build_request_body::build_request_body(
        model, tool_store, messages, true, preset, max_tokens,
    )?;
    let format = Format::OpenAIChatCompletions;
    let endpoint =
        provider
            .get_endpoint(format)
            .ok_or_else(|| CreateStreamRequestError::MissingEndpoint {
                provider_id: provider.id().to_owned(),
                format,
            })?;
    let mut headers = build_request_headers(&key)?;
    compat::adapt_request(
        provider.provider_tag(),
        model.model_tag(),
        &mut headers,
        &mut body,
    )?;
    let response = tokio::time::timeout(
        Duration::from_millis(network_parameter.streaming_first_token_timeout),
        send_request(&http, endpoint, headers, &body),
    )
    .await
    .map_err(|_| CreateStreamRequestError::RequestTimeout)??;

    parse_response_stream::parse_response_stream(
        compat::ResponseAdapter::new(provider.provider_tag(), model.model_tag()),
        response,
        &network_parameter,
    )
    .await
}
