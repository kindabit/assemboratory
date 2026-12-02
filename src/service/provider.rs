mod create_model_response_stream;

use std::pin::Pin;

use futures_util::{Stream, StreamExt};
use thiserror::Error;

use crate::{
    service::{
        provider_store::{
            ProviderStore, ValidateQuadError,
            types::{Format, Preset},
        },
        tool_store::ToolStore,
    },
    types::{
        AbstractCotMessage, AbstractMessage, AbstractOutputMessage, AbstractToolCallMessage,
        ModelResponse, ModelResponseDelta, ModelResponseSnapshot, NetworkParameter,
    },
};

pub struct RequestParameterBundle {
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub key: String,
    pub messages: Vec<AbstractMessage>,
    pub network_parameter: NetworkParameter,
}

type ModelResponseStream = Pin<
    Box<dyn Stream<Item = Result<ModelResponseDelta, CreateStreamRequestError>> + Send + 'static>,
>;

pub struct StreamRequest {
    stream: ModelResponseStream,
    snapshot: ModelResponseSnapshot,
}

impl StreamRequest {
    pub async fn next(&mut self) -> Option<Result<ModelResponseDelta, StreamRequestNextError>> {
        // 取得指定索引的工具调用可变引用，必要时用空调用补齐中间位置。
        //
        // `index` 是远端流式工具调用索引
        fn tool_call_mut(
            tool_calls: &mut Vec<AbstractToolCallMessage>,
            index: i64,
        ) -> Result<&mut AbstractToolCallMessage, StreamRequestNextError> {
            let index = usize::try_from(index).map_err(|_| {
                StreamRequestNextError::InvalidToolCallIndex {
                    index: index.to_string(),
                }
            })?;
            let new_len = index.checked_add(1).ok_or_else(|| {
                StreamRequestNextError::InvalidToolCallIndex {
                    index: index.to_string(),
                }
            })?;

            if new_len > tool_calls.len() {
                // 使用可失败的容量预留，把异常大的远端索引转换为错误，避免容量溢出导致 panic。
                tool_calls
                    .try_reserve(new_len - tool_calls.len())
                    .map_err(|_| StreamRequestNextError::InvalidToolCallIndex {
                        index: index.to_string(),
                    })?;
                tool_calls.resize_with(new_len, || AbstractToolCallMessage {
                    id: String::new(),
                    name: String::new(),
                    arguments: String::new(),
                });
            }

            Ok(&mut tool_calls[index])
        }

        // 将一个流式响应增量合并进当前快照
        let mut accumulate =
            |delta: ModelResponseDelta| -> Result<ModelResponseDelta, StreamRequestNextError> {
                match &delta {
                    ModelResponseDelta::Cot(AbstractCotMessage { text }) => {
                        self.snapshot.cot.text.push_str(text)
                    }
                    ModelResponseDelta::Output(AbstractOutputMessage { text }) => {
                        self.snapshot.output.text.push_str(text)
                    }
                    ModelResponseDelta::ToolCallId { index, text } => {
                        tool_call_mut(&mut self.snapshot.tool_calls, *index)?
                            .id
                            .push_str(text)
                    }
                    ModelResponseDelta::ToolCallName { index, text } => {
                        tool_call_mut(&mut self.snapshot.tool_calls, *index)?
                            .name
                            .push_str(text)
                    }
                    ModelResponseDelta::ToolCallArguments { index, text } => {
                        tool_call_mut(&mut self.snapshot.tool_calls, *index)?
                            .arguments
                            .push_str(text)
                    }
                    ModelResponseDelta::Usage(usage) => self.snapshot.usage = Some(usage.clone()),
                    ModelResponseDelta::Finish(finish_reason) => {
                        self.snapshot.finish_reason = Some(finish_reason.clone())
                    }
                }
                Ok(delta)
            };

        match self.stream.next().await {
            Some(item) => match item {
                Ok(delta) => Some(accumulate(delta.clone())),
                Err(err) => Some(Err(StreamRequestNextError::CreateStreamRequestError(err))),
            },
            None => None,
        }
    }

    pub fn snapshot(&self) -> &ModelResponseSnapshot {
        &self.snapshot
    }

    pub fn into_response(self) -> Result<ModelResponse, StreamRequestIntoResponseError> {
        let ModelResponseSnapshot {
            output,
            cot,
            tool_calls,
            finish_reason,
            usage,
        } = self.snapshot;

        let finish_reason =
            finish_reason.ok_or(StreamRequestIntoResponseError::FinishReasonIncomplete)?;
        let usage = usage.ok_or(StreamRequestIntoResponseError::UsageIncomplete)?;

        Ok(ModelResponse {
            output,
            cot,
            tool_calls,
            finish_reason,
            usage,
        })
    }
}

#[cfg(test)]
pub(crate) fn stream_request_for_test(
    receiver: tokio::sync::mpsc::Receiver<ModelResponseDelta>,
) -> StreamRequest {
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|delta| {
            (
                Ok::<ModelResponseDelta, CreateStreamRequestError>(delta),
                receiver,
            )
        })
    });
    StreamRequest {
        stream: Box::pin(stream),
        snapshot: ModelResponseSnapshot::default(),
    }
}

#[cfg(test)]
pub(crate) fn fallible_stream_request_for_test(
    receiver: tokio::sync::mpsc::Receiver<Result<ModelResponseDelta, CreateStreamRequestError>>,
) -> StreamRequest {
    let stream = futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|result| (result, receiver))
    });
    StreamRequest {
        stream: Box::pin(stream),
        snapshot: ModelResponseSnapshot::default(),
    }
}

#[cfg(test)]
pub(crate) fn stream_request_with_results_for_test(
    results: Vec<Result<ModelResponseDelta, CreateStreamRequestError>>,
) -> StreamRequest {
    StreamRequest {
        stream: Box::pin(futures_util::stream::iter(results)),
        snapshot: ModelResponseSnapshot::default(),
    }
}

pub async fn create_stream_request(
    parameter: RequestParameterBundle,
    tool_store: &ToolStore,
    provider_store: &ProviderStore,
) -> Result<StreamRequest, CreateStreamRequestError> {
    let (provider, model) = provider_store.validate_quad(
        &parameter.provider_id,
        &parameter.model_id,
        parameter.format,
        parameter.preset,
    )?;
    let stream = create_model_response_stream::create_model_response_stream(
        provider,
        model,
        tool_store,
        parameter.format,
        parameter.preset,
        &parameter.key,
        parameter.messages,
        &parameter.network_parameter,
    )
    .await?;
    Ok(StreamRequest {
        stream,
        snapshot: ModelResponseSnapshot {
            output: AbstractOutputMessage {
                text: String::new(),
            },
            cot: AbstractCotMessage {
                text: String::new(),
            },
            tool_calls: Vec::new(),
            finish_reason: None,
            usage: None,
        },
    })
}

#[derive(Error, Debug)]
pub enum CreateStreamRequestError {
    #[error(transparent)]
    ValidateQuadError(#[from] ValidateQuadError),
    #[error(transparent)]
    FailToCreateHttpClient(reqwest::Error),
    #[error("invalid api key")]
    InvalidApiKey,
    #[error("request timeout")]
    RequestTimeout,
    #[error("connection error: {url}")]
    ConnectionError { url: String },
    #[error("missing endpoint, provider: {provider_id}, format: {format:?}")]
    MissingEndpoint { provider_id: String, format: Format },
    #[error("invalid message sequence: {reason}")]
    InvalidMessageSequence { reason: String },
    #[error("unsupported media, model: {model}, mime: {mime}")]
    UnsupportedMedia { model: String, mime: String },
    #[error("unsupported preset, model: {model}, preset: {preset:?}")]
    UnsupportedPreset { model: String, preset: Preset },
    #[error("http status error, status code: {status_code}, body: {body}")]
    HttpStatusError { status_code: u16, body: String },
    #[error("invalid response: {message}")]
    InvalidResponse { message: String },
}

#[derive(Error, Debug)]
pub enum StreamRequestNextError {
    #[error(transparent)]
    CreateStreamRequestError(CreateStreamRequestError),
    #[error("invalid tool call index")]
    InvalidToolCallIndex { index: String },
}

#[derive(Error, Debug)]
pub enum StreamRequestIntoResponseError {
    #[error("finish reason incomplete")]
    FinishReasonIncomplete,
    #[error("usage incomplete")]
    UsageIncomplete,
}
