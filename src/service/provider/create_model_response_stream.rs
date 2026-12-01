use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::Value;

use crate::{
    service::{
        provider::{CreateStreamRequestError, ModelResponseStream},
        provider_store::types::{Format, Model, Preset, Provider, ProviderTag},
        tool_store::ToolStore,
    },
    types::{AbstractMessage, NetworkParameter},
};

mod sse_decoder;

mod openai_chat_completions;

pub async fn create_model_response_stream(
    provider: &Provider,
    model: &Model,
    tool_store: &ToolStore,
    format: Format,
    preset: Preset,
    key: &str,
    messages: Vec<AbstractMessage>,
    network_parameter: &NetworkParameter,
) -> Result<ModelResponseStream, CreateStreamRequestError> {
    match format {
        Format::OpenAIChatCompletions => {
            openai_chat_completions::request_stream(
                provider,
                model,
                preset,
                tool_store,
                key,
                messages,
                network_parameter,
            )
            .await
        }
    }
}

fn create_http_client(
    network_parameter: &NetworkParameter,
) -> Result<reqwest::Client, CreateStreamRequestError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(network_parameter.connection_timeout))
        .build()
        .map_err(|error| {
            tracing::error!("fail to create provider HTTP client: {error:?}");
            CreateStreamRequestError::FailToCreateHttpClient(error)
        })
}

fn build_request_headers(
    provider: &Provider,
    key: &str,
) -> Result<HeaderMap, CreateStreamRequestError> {
    let authorization = match provider.provider_tag() {
        ProviderTag::CommandCode => HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| CreateStreamRequestError::InvalidApiKey)?,
    };

    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, authorization);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    Ok(headers)
}

async fn send_request(
    http: &reqwest::Client,
    endpoint: &str,
    headers: HeaderMap,
    body: &Value,
) -> Result<reqwest::Response, CreateStreamRequestError> {
    http.post(endpoint)
        .headers(headers)
        .json(body)
        .send()
        .await
        .map_err(|error| map_transport_error(error, endpoint))
}

async fn read_response_body(
    response: reqwest::Response,
    timeout: Option<Duration>,
) -> Result<Vec<u8>, CreateStreamRequestError> {
    let endpoint = response.url().to_string();
    let read = response.bytes();
    let result = match timeout {
        Some(duration) => tokio::time::timeout(duration, read)
            .await
            .map_err(|_| CreateStreamRequestError::RequestTimeout)?,
        None => read.await,
    };
    result
        .map(|body| body.to_vec())
        .map_err(|error| map_transport_error(error, &endpoint))
}

fn map_transport_error(error: reqwest::Error, endpoint: &str) -> CreateStreamRequestError {
    if error.is_timeout() {
        CreateStreamRequestError::RequestTimeout
    } else {
        CreateStreamRequestError::ConnectionError {
            url: endpoint.to_string(),
        }
    }
}
