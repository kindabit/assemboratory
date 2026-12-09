//! 把 MCP 服务器提供的工具接入 ToolStore。
//!
//! MCP 只支持远程 Streamable HTTP 服务：配置里的 headers 全部作为自定义 HTTP
//! 头发送，Authorization 也直接使用配置中的完整值，不走 transport 的 auth_header。

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{
    Url,
    header::{HeaderName, HeaderValue},
};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, CallToolResult, ContentBlock, Tool},
    service::{ClientInitializeError, Peer, RunningService, ServiceError},
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use tokio::{fs, sync::Mutex, time::timeout};
use tokio_util::sync::CancellationToken;

use crate::types::AbstractMedia;

use super::{
    RawToolResult, ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction, no_preflight,
    text_error,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const LIST_TOOLS_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TOOL_TIMEOUT: Duration = Duration::from_secs(60);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MODEL_TOOL_NAME_LENGTH: usize = 64;

/// 一个已经完成初始化的 MCP 客户端。
pub(super) struct McpClient {
    id: String,
    service: Mutex<RunningService<RoleClient, ()>>,
}

impl McpClient {
    pub(super) async fn shutdown(&self) {
        let mut service = self.service.lock().await;
        close_service(&self.id, &mut service).await;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpServerFileEntry {
    id: String,
    enabled: bool,
    server_type: String,
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
}

#[derive(Debug, Error)]
pub enum InitializeMcpToolsError {
    #[error("读取 MCP 配置 {path:?} 失败：{source}")]
    ReadConfig {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("解析 MCP 配置 {path:?} 失败：{source}")]
    ParseConfig {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("MCP server id 不能为空")]
    EmptyServerId,
    #[error("MCP server id {id:?} 不能包含 '.'")]
    ServerIdContainsDot { id: String },
    #[error("MCP server id {id:?} 重复")]
    DuplicateServerId { id: String },
    #[error("MCP server {id:?} 的 server_type 必须是 \"RemoteKey\"，实际为 {server_type:?}")]
    UnsupportedServerType { id: String, server_type: String },
    #[error("MCP server {id:?} 的 URL {url:?} 非法：{reason}")]
    InvalidUrl {
        id: String,
        url: String,
        reason: String,
    },
    #[error("MCP server {id:?} 的 header 名 {name:?} 非法：{reason}")]
    InvalidHeaderName {
        id: String,
        name: String,
        reason: String,
    },
    #[error("MCP server {id:?} 的 header {name:?} 的值非法")]
    InvalidHeaderValue { id: String, name: String },
    #[error("MCP server {id:?} 连接失败：{source}")]
    Connect {
        id: String,
        #[source]
        source: ClientInitializeError,
    },
    #[error("MCP server {id:?} 在 {seconds} 秒内没有完成连接")]
    ConnectTimeout { id: String, seconds: u64 },
    #[error("MCP server {id:?} 获取工具列表失败：{source}")]
    ListTools {
        id: String,
        #[source]
        source: ServiceError,
    },
    #[error("MCP server {id:?} 在 {seconds} 秒内没有返回工具列表")]
    ListToolsTimeout { id: String, seconds: u64 },
    #[error("MCP server id {id:?} 包含不支持的字符，只允许 ASCII 字母、数字、下划线和连字符")]
    InvalidServerIdCharacters { id: String },
    #[error("MCP server {id:?} 返回了空名称的工具")]
    EmptyToolName { id: String },
    #[error(
        "MCP server {id:?} 的工具名 {name:?} 包含不支持的字符，只允许 ASCII 字母、数字、下划线和连字符"
    )]
    InvalidToolNameCharacters { id: String, name: String },
    #[error("MCP 工具全名 {name:?} 超过 64 字节")]
    ToolNameTooLong { name: String },
    #[error("MCP 工具全名 {name:?} 冲突")]
    DuplicateToolName { name: String },
}

pub(super) async fn initialize_mcp_tools(
    path: &Path,
) -> Result<(Vec<McpClient>, Vec<ToolDefinition>), InitializeMcpToolsError> {
    let contents = match fs::read_to_string(path).await {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new()));
        }
        Err(source) => {
            return Err(InitializeMcpToolsError::ReadConfig {
                path: path.to_owned(),
                source,
            });
        }
    };
    let entries =
        parse_server_entries(&contents).map_err(|source| InitializeMcpToolsError::ParseConfig {
            path: path.to_owned(),
            source,
        })?;

    let mut clients = Vec::new();
    let mut definitions = Vec::new();
    let mut server_ids = HashSet::new();
    let mut tool_names = HashSet::new();
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        if !server_ids.insert(entry.id.clone()) {
            let error = InitializeMcpToolsError::DuplicateServerId { id: entry.id };
            shutdown_clients(&clients).await;
            return Err(error);
        }
        if let Err(error) = add_server(entry, &mut clients, &mut definitions, &mut tool_names).await
        {
            shutdown_clients(&clients).await;
            return Err(error);
        }
    }
    Ok((clients, definitions))
}

fn parse_server_entries(contents: &str) -> Result<Vec<McpServerFileEntry>, serde_json::Error> {
    serde_json::from_str(contents)
}

async fn add_server(
    entry: McpServerFileEntry,
    clients: &mut Vec<McpClient>,
    definitions: &mut Vec<ToolDefinition>,
    tool_names: &mut HashSet<String>,
) -> Result<(), InitializeMcpToolsError> {
    validate_server_id(&entry.id)?;
    if entry.server_type != "RemoteKey" {
        return Err(InitializeMcpToolsError::UnsupportedServerType {
            id: entry.id,
            server_type: entry.server_type,
        });
    }
    validate_url(&entry.id, &entry.url)?;
    let headers = build_headers(&entry.id, &entry.headers)?;

    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(entry.url).custom_headers(headers),
    );
    let service = match timeout(CONNECT_TIMEOUT, ().serve(transport)).await {
        Ok(Ok(service)) => service,
        Ok(Err(source)) => {
            return Err(InitializeMcpToolsError::Connect {
                id: entry.id,
                source,
            });
        }
        Err(_) => {
            return Err(InitializeMcpToolsError::ConnectTimeout {
                id: entry.id,
                seconds: CONNECT_TIMEOUT.as_secs(),
            });
        }
    };

    let id = entry.id;
    clients.push(McpClient {
        id: id.clone(),
        service: Mutex::new(service),
    });
    let peer = {
        let client = clients.last().expect("the MCP client was just pushed");
        let service = client.service.lock().await;
        service.peer().clone()
    };

    let tools = match timeout(LIST_TOOLS_TIMEOUT, peer.list_all_tools()).await {
        Ok(Ok(tools)) => tools,
        Ok(Err(source)) => {
            return Err(InitializeMcpToolsError::ListTools { id, source });
        }
        Err(_) => {
            return Err(InitializeMcpToolsError::ListToolsTimeout {
                id,
                seconds: LIST_TOOLS_TIMEOUT.as_secs(),
            });
        }
    };

    let mut server_definitions = Vec::with_capacity(tools.len());
    for tool in tools {
        let Tool {
            name,
            description,
            input_schema,
            ..
        } = tool;
        let remote_name = name.into_owned();
        let full_name = model_tool_name(&id, &remote_name)?;
        if !tool_names.insert(full_name.clone()) {
            return Err(InitializeMcpToolsError::DuplicateToolName { name: full_name });
        }

        let description = description
            .map(|value| value.into_owned())
            .unwrap_or_default();
        let parameters_schema = Value::Object(input_schema.as_ref().clone());
        let tool_peer = peer.clone();
        let tool_remote_name = remote_name.clone();
        let tool_full_name = full_name.clone();
        server_definitions.push(ToolDefinition {
            name: full_name,
            description,
            parameters_schema,
            interact: no_interaction,
            approval_path: None,
            preflight: no_preflight,
            exec: Arc::new(move |_system, _agent_id, parameter, cancel| {
                let peer = tool_peer.clone();
                let remote_name = tool_remote_name.clone();
                let full_name = tool_full_name.clone();
                ToolExecOutcome::Sync(Box::pin(async move {
                    execute_mcp_tool(peer, remote_name, full_name, parameter, cancel).await
                }))
            }),
        });
    }
    definitions.extend(server_definitions);
    Ok(())
}

fn model_tool_name(id: &str, remote_name: &str) -> Result<String, InitializeMcpToolsError> {
    if remote_name.is_empty() {
        return Err(InitializeMcpToolsError::EmptyToolName { id: id.to_owned() });
    }
    if !remote_name.chars().all(is_model_tool_name_char) {
        return Err(InitializeMcpToolsError::InvalidToolNameCharacters {
            id: id.to_owned(),
            name: remote_name.to_owned(),
        });
    }
    let full_name = format!("mcp__{id}__{remote_name}");
    if full_name.len() > MAX_MODEL_TOOL_NAME_LENGTH {
        return Err(InitializeMcpToolsError::ToolNameTooLong { name: full_name });
    }
    Ok(full_name)
}

fn is_model_tool_name_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

fn validate_server_id(id: &str) -> Result<(), InitializeMcpToolsError> {
    if id.trim().is_empty() {
        return Err(InitializeMcpToolsError::EmptyServerId);
    }
    if id.contains('.') {
        return Err(InitializeMcpToolsError::ServerIdContainsDot { id: id.to_owned() });
    }
    if !id.chars().all(is_model_tool_name_char) {
        return Err(InitializeMcpToolsError::InvalidServerIdCharacters { id: id.to_owned() });
    }
    Ok(())
}

fn validate_url(id: &str, url: &str) -> Result<(), InitializeMcpToolsError> {
    let parsed = Url::parse(url).map_err(|error| InitializeMcpToolsError::InvalidUrl {
        id: id.to_owned(),
        url: url.to_owned(),
        reason: error.to_string(),
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(InitializeMcpToolsError::InvalidUrl {
            id: id.to_owned(),
            url: url.to_owned(),
            reason: "只支持 http 和 https".to_owned(),
        });
    }
    Ok(())
}

fn build_headers(
    id: &str,
    headers: &HashMap<String, String>,
) -> Result<HashMap<HeaderName, HeaderValue>, InitializeMcpToolsError> {
    headers
        .iter()
        .map(|(name, value)| {
            let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|error| {
                InitializeMcpToolsError::InvalidHeaderName {
                    id: id.to_owned(),
                    name: name.clone(),
                    reason: error.to_string(),
                }
            })?;
            let header_value = HeaderValue::from_str(value).map_err(|_| {
                InitializeMcpToolsError::InvalidHeaderValue {
                    id: id.to_owned(),
                    name: name.clone(),
                }
            })?;
            Ok((header_name, header_value))
        })
        .collect()
}

async fn execute_mcp_tool(
    peer: Peer<RoleClient>,
    remote_name: String,
    full_name: String,
    parameter: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    let Value::Object(arguments) = parameter else {
        return text_error("参数非法，工具参数必须是 JSON 对象");
    };

    let request = CallToolRequestParams::new(remote_name).with_arguments(arguments);
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        response = timeout(CALL_TOOL_TIMEOUT, peer.call_tool(request)) => response,
    };

    match response {
        Err(_) => text_error(format!(
            "调用 MCP 工具 {full_name} 超时（{} 秒）",
            CALL_TOOL_TIMEOUT.as_secs()
        )),
        Ok(Err(error)) => text_error(format!("调用 MCP 工具 {full_name} 失败：{error}")),
        Ok(Ok(result)) => call_tool_result_to_exec(result),
    }
}

fn call_tool_result_to_exec(result: CallToolResult) -> ToolExecResult {
    let is_error = result.is_error.unwrap_or(false);
    let mut text = String::new();
    let mut media_list = Vec::new();

    for content in result.content {
        match content {
            ContentBlock::Text(content) => append_text(&mut text, &content.text),
            ContentBlock::Image(content) => match STANDARD.decode(&content.data) {
                Ok(blob) => media_list.push(AbstractMedia {
                    mime: content.mime_type,
                    blob,
                }),
                Err(error) => append_text(&mut text, &format!("[无法解码图片内容：{error}]")),
            },
            other => match serde_json::to_string(&other) {
                Ok(serialized) => append_text(&mut text, &serialized),
                Err(error) => append_text(&mut text, &format!("[无法序列化工具内容：{error}]")),
            },
        }
    }

    if let Some(structured) = result.structured_content {
        let serialized = serde_json::to_string(&structured)
            .unwrap_or_else(|error| format!("[无法序列化结构化结果：{error}]"));
        append_text(&mut text, &serialized);
    }

    if is_error {
        text_error(text)
    } else {
        Some(Ok(RawToolResult { text, media_list }))
    }
}

fn append_text(text: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(piece);
}

async fn shutdown_clients(clients: &[McpClient]) {
    for client in clients {
        client.shutdown().await;
    }
}

async fn close_service(id: &str, service: &mut RunningService<RoleClient, ()>) {
    match service.close_with_timeout(SHUTDOWN_TIMEOUT).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            tracing::warn!(server_id = id, "关闭 MCP 客户端超时");
        }
        Err(error) => {
            tracing::warn!(server_id = id, %error, "关闭 MCP 客户端失败");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn missing_config_disables_mcp() {
        let directory = tempfile::tempdir().unwrap();
        let (clients, definitions) = initialize_mcp_tools(&directory.path().join("missing.json"))
            .await
            .unwrap();
        assert!(clients.is_empty());
        assert!(definitions.is_empty());
    }

    #[test]
    fn parses_bool_enabled_values() {
        let entries = parse_server_entries(
            r#"[
                {
                    "id": "context7",
                    "enabled": true,
                    "server_type": "RemoteKey",
                    "url": "https://mcp.example.com/mcp"
                },
                {
                    "id": "disabled",
                    "enabled": false,
                    "server_type": "RemoteKey",
                    "url": "https://mcp.example.com/mcp"
                }
            ]"#,
        )
        .unwrap();
        assert!(entries[0].enabled);
        assert!(!entries[1].enabled);
    }

    #[test]
    fn rejects_non_bool_enabled_values() {
        for enabled in [json!("true"), json!("false"), json!("yes"), json!(1)] {
            let result = serde_json::from_value::<McpServerFileEntry>(json!({
                "id": "context7",
                "enabled": enabled,
                "server_type": "RemoteKey",
                "url": "https://mcp.example.com/mcp"
            }));
            assert!(result.is_err());
        }
    }

    #[test]
    fn rejects_unknown_fields_and_non_http_urls() {
        assert!(
            serde_json::from_value::<McpServerFileEntry>(json!({
                "id": "context7",
                "enabled": true,
                "server_type": "RemoteKey",
                "url": "https://mcp.example.com/mcp",
                "unknown": 1
            }))
            .is_err()
        );
        assert!(validate_url("context7", "file:///tmp/mcp").is_err());
        assert!(validate_url("context7", "https://mcp.example.com/mcp").is_ok());
    }

    #[test]
    fn validates_server_ids() {
        assert!(matches!(
            validate_server_id(""),
            Err(InitializeMcpToolsError::EmptyServerId)
        ));
        assert!(matches!(
            validate_server_id("context.7"),
            Err(InitializeMcpToolsError::ServerIdContainsDot { .. })
        ));
        assert!(matches!(
            validate_server_id("context 7"),
            Err(InitializeMcpToolsError::InvalidServerIdCharacters { .. })
        ));
        assert!(validate_server_id("context7").is_ok());
    }

    #[test]
    fn creates_provider_compatible_mcp_tool_names() {
        assert_eq!(
            model_tool_name("context7", "query-docs").unwrap(),
            "mcp__context7__query-docs"
        );
        assert!(matches!(
            model_tool_name("context7", "query.docs"),
            Err(InitializeMcpToolsError::InvalidToolNameCharacters { .. })
        ));
        assert!(matches!(
            model_tool_name("context7", &"x".repeat(61)),
            Err(InitializeMcpToolsError::ToolNameTooLong { .. })
        ));
    }

    #[test]
    fn converts_call_tool_content_to_text_and_media() {
        let result: CallToolResult = serde_json::from_value(json!({
            "content": [
                { "type": "text", "text": "hello" },
                { "type": "text", "text": "world" },
                {
                    "type": "image",
                    "data": STANDARD.encode([1u8, 2, 3]),
                    "mimeType": "image/png"
                }
            ],
            "structuredContent": { "ok": true }
        }))
        .unwrap();

        let Some(Ok(result)) = call_tool_result_to_exec(result) else {
            panic!("expected a successful tool result");
        };
        assert_eq!(result.text, "hello\nworld\n{\"ok\":true}");
        assert_eq!(result.media_list.len(), 1);
        assert_eq!(result.media_list[0].mime, "image/png");
        assert_eq!(result.media_list[0].blob, vec![1u8, 2, 3]);
    }

    #[test]
    fn keeps_tool_error_results_as_errors() {
        let result: CallToolResult = serde_json::from_value(json!({
            "content": [{ "type": "text", "text": "boom" }],
            "isError": true
        }))
        .unwrap();

        let Some(Err(error)) = call_tool_result_to_exec(result) else {
            panic!("expected an error tool result");
        };
        assert_eq!(error, "boom");
    }
}
