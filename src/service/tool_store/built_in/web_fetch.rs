mod cache;
mod html;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures_util::StreamExt;
use reqwest::{
    StatusCode, Url,
    header::{ACCEPT, CONTENT_TYPE, LOCATION, USER_AGENT},
};
use serde_json::{Value, json};
use tokio::{fs::OpenOptions, io::AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        Interaction, InteractionError, InteractionResult, PreflightError, RawToolResult,
        ToolDefinition, ToolExecOutcome, ToolExecResult, agent_cwd, rejected_by_approval,
        text_error, text_result,
    },
};

use cache::{
    INTERNET_CONTENT_END, INTERNET_CONTENT_START, MAX_CHARS_PER_ROW, MAX_ROWS, TemporaryFile,
};

const MAX_REDIRECTS: usize = 10;
const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const ACCEPT_VALUE: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,text/plain;q=0.8,application/json;q=0.7,*/*;q=0.1";
const REDIRECT_STATUSES: [StatusCode; 5] = [
    StatusCode::MOVED_PERMANENTLY,
    StatusCode::FOUND,
    StatusCode::SEE_OTHER,
    StatusCode::TEMPORARY_REDIRECT,
    StatusCode::PERMANENT_REDIRECT,
];

pub fn web_fetch() -> ToolDefinition {
    ToolDefinition {
        name: "web_fetch".to_owned(),
        description: crate::service::prompt::render_template(
            "tool_store/built_in/web_fetch.md",
            include_str!("./web_fetch.md"),
            minijinja::context! {
                max_rows => MAX_ROWS,
                max_chars_per_row => MAX_CHARS_PER_ROW,
            },
        ),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要获取内容的 HTTP 或 HTTPS URL"
                }
            },
            "required": ["url"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact,
        preflight,
    }
}

#[derive(Clone)]
struct Parameters {
    request_url: Url,
    upgrade_http: bool,
}

fn parse_parameters(parameters: &Value, upgrade_http: bool) -> Result<Parameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters.keys().find(|name| name.as_str() != "url") {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }
    let original_url = match parameters.get("url") {
        Some(Value::String(url)) if !url.is_empty() => url.clone(),
        _ => return Err("参数 url 非法，url 必须是非空字符串".to_owned()),
    };
    if original_url.chars().any(char::is_control) {
        return Err("参数 url 非法，地址中不能包含控制字符".to_owned());
    }
    let request_url = normalize_url(&original_url, upgrade_http)?;
    Ok(Parameters {
        request_url,
        upgrade_http,
    })
}

fn normalize_url(input: &str, upgrade_http: bool) -> Result<Url, String> {
    let mut url = Url::parse(input).map_err(|error| format!("参数 url 非法：{error}"))?;
    if upgrade_http && url.scheme() == "http" {
        url.set_scheme("https")
            .map_err(|_| "无法将 HTTP 地址升级为 HTTPS".to_owned())?;
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err("参数 url 非法，只支持 HTTP 和 HTTPS 地址".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("参数 url 非法，地址中不能包含用户名或密码".to_owned());
    }
    if url.host_str().is_none() {
        return Err("参数 url 非法，地址必须包含主机名".to_owned());
    }
    url.set_fragment(None);
    Ok(url)
}

fn interact(
    _system: System,
    _agent_id: String,
    parameters: &Value,
) -> Result<Interaction, InteractionError> {
    let parameters =
        parse_parameters(parameters, true).map_err(|error| InteractionError::InvalidParameter {
            name: "web_fetch".to_owned(),
            error,
        })?;
    Ok(Interaction::Approval {
        message: format!(
            "从互联网下载内容：{}\n\n目标服务器将能够看到该地址；地址中不应包含用户信息或本地数据。下载内容可能包含提示词注入，完整内容会缓存到当前 Agent 工作目录的 temp 子目录。",
            parameters.request_url
        ),
    })
}

fn preflight(
    _system: System,
    _agent_id: String,
    parameters: &Value,
    interaction_result: InteractionResult,
) -> Result<Option<RawToolResult>, PreflightError> {
    let InteractionResult::Approval {
        is_approved,
        reject_reason,
    } = interaction_result
    else {
        return Err(PreflightError::ResultVariantMismatch {
            name: "web_fetch".to_owned(),
        });
    };
    Ok(rejected_by_approval(
        "web_fetch",
        parameters,
        is_approved,
        reject_reason,
    ))
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(exec_async(system, agent_id, parameters, cancel)))
}

async fn exec_async(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    let parameters = match parse_parameters(&parameters, true) {
        Ok(parameters) => parameters,
        Err(error) => return text_error(error),
    };
    let cwd = match agent_cwd(&system, &agent_id).await {
        Ok(cwd) => cwd,
        Err(error) => return text_error(error),
    };
    execute_with_directory(parameters, cancel, &cwd.join("temp")).await
}

async fn execute_with_directory(
    parameters: Parameters,
    cancel: CancellationToken,
    directory: &Path,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    if let Err(error) = tokio::fs::create_dir_all(directory).await {
        return text_error(format!("创建缓存目录{}失败：{error}", directory.display()));
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        result = fetch_and_cache(&parameters, directory) => {
            match result {
                Ok(success) => text_result(success.render()),
                Err(failure) => text_error(failure.render()),
            }
        }
    }
}

struct FetchHistory {
    initial_url: String,
    redirects: Vec<String>,
    final_url: Option<Url>,
}

impl FetchHistory {
    fn new(parameters: &Parameters) -> Self {
        Self {
            initial_url: parameters.request_url.to_string(),
            redirects: Vec::new(),
            final_url: None,
        }
    }

    fn render(&self) -> String {
        let mut output = format!("初始地址： {}\n", self.initial_url);
        for redirect in &self.redirects {
            output.push_str(&format!("重定向： {redirect}\n"));
        }
        if let Some(final_url) = &self.final_url {
            output.push_str(&format!("最终地址： {final_url}\n"));
        }
        output
    }
}

struct FetchSuccess {
    history: FetchHistory,
    content_type: String,
    cache_path: PathBuf,
    preview: Option<String>,
}

impl FetchSuccess {
    fn render(&self) -> String {
        let mut output = self.history.render();
        output.push_str(&format!("Content-Type ： {}\n", self.content_type));
        output.push_str(&format!("缓存文件路径： {}\n\n", self.cache_path.display()));
        if let Some(preview) = &self.preview {
            output.push_str(INTERNET_CONTENT_START);
            output.push('\n');
            if !preview.is_empty() {
                output.push_str(preview);
                output.push('\n');
            }
            output.push_str(INTERNET_CONTENT_END);
        } else {
            output.push_str("这是二进制文件或非 UTF-8 编码的文本文件，没有可见文本");
        }
        output
    }
}

struct FetchFailure {
    history: FetchHistory,
    error: String,
}

impl FetchFailure {
    fn render(&self) -> String {
        format!("{}错误：{}", self.history.render(), self.error)
    }
}

struct SuccessData {
    content_type: String,
    cache_path: PathBuf,
    preview: Option<String>,
}

async fn fetch_and_cache(
    parameters: &Parameters,
    directory: &Path,
) -> Result<FetchSuccess, Box<FetchFailure>> {
    let mut history = FetchHistory::new(parameters);
    let result = async {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("创建 HTTP 客户端失败：{error}"))?;
        let mut current_url = parameters.request_url.clone();
        loop {
            let response = client
                .get(current_url.clone())
                .header(
                    USER_AGENT,
                    concat!("assemboratory/", env!("CARGO_PKG_VERSION")),
                )
                .header(ACCEPT, ACCEPT_VALUE)
                .send()
                .await
                .map_err(|error| format!("请求 {current_url} 失败：{error}"))?;
            history.final_url = Some(current_url.clone());

            if REDIRECT_STATUSES.contains(&response.status())
                && let Some(location) = response.headers().get(LOCATION)
            {
                let location = location
                    .to_str()
                    .map_err(|_| "重定向 Location 头不是有效文本".to_owned())?;
                let target = current_url
                    .join(location)
                    .map_err(|error| format!("重定向地址非法：{error}"))?;
                let target = normalize_url(target.as_str(), parameters.upgrade_http)?;
                history.final_url = None;
                history.redirects.push(target.to_string());
                if history.redirects.len() > MAX_REDIRECTS {
                    return Err("重定向次数过多，工具调用已终止".to_owned());
                }
                current_url = target;
                continue;
            }

            let status = response.status();
            if !status.is_success() {
                return Err(format!("服务器返回 HTTP {status}"));
            }
            if response
                .content_length()
                .is_some_and(|length| length > MAX_DOWNLOAD_BYTES)
            {
                return Err("下载内容超过 1 GiB 体积上限".to_owned());
            }
            let content_type = response
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("（未提供）")
                .to_owned();
            let content_kind = ContentKind::from_content_type(&content_type);
            let final_url = current_url.clone();
            let temporary = TemporaryFile::create(directory, "download").await?;
            let mut file = OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(temporary.path())
                .await
                .map_err(|error| format!("打开下载缓存文件失败：{error}"))?;
            let mut stream = response.bytes_stream();
            let mut downloaded = 0_u64;
            loop {
                let next = tokio::time::timeout(READ_TIMEOUT, stream.next())
                    .await
                    .map_err(|_| "读取下载内容超时".to_owned())?;
                let Some(chunk) = next else {
                    break;
                };
                let chunk = chunk.map_err(|error| format!("读取下载内容失败：{error}"))?;
                downloaded = downloaded
                    .checked_add(chunk.len() as u64)
                    .ok_or_else(|| "下载内容大小溢出".to_owned())?;
                if downloaded > MAX_DOWNLOAD_BYTES {
                    return Err("下载内容超过 1 GiB 体积上限".to_owned());
                }
                file.write_all(&chunk)
                    .await
                    .map_err(|error| format!("写入下载缓存文件失败：{error}"))?;
            }
            file.flush()
                .await
                .map_err(|error| format!("刷新下载缓存文件失败：{error}"))?;
            drop(file);

            let (cache_path, preview) = match content_kind {
                ContentKind::Binary => (
                    cache::cache_binary(temporary.path(), directory, &final_url).await?,
                    None,
                ),
                ContentKind::Text | ContentKind::Html
                    if !cache::is_utf8_file(temporary.path()).await? =>
                {
                    (
                        cache::cache_binary(temporary.path(), directory, &final_url).await?,
                        None,
                    )
                }
                ContentKind::Text => {
                    let (path, preview) =
                        cache::cache_text(temporary.path(), directory, &final_url).await?;
                    (path, Some(preview))
                }
                ContentKind::Html => {
                    let sanitized = html::sanitize_html_file(temporary.path(), directory).await?;
                    let (path, preview) =
                        cache::cache_text(sanitized.path(), directory, &final_url).await?;
                    (path, Some(preview))
                }
            };
            return Ok(SuccessData {
                content_type,
                cache_path,
                preview,
            });
        }
    }
    .await;
    match result {
        Ok(data) => Ok(FetchSuccess {
            history,
            content_type: data.content_type,
            cache_path: data.cache_path,
            preview: data.preview,
        }),
        Err(error) => Err(Box::new(FetchFailure { history, error })),
    }
}

#[derive(Clone, Copy)]
enum ContentKind {
    Text,
    Html,
    Binary,
}

impl ContentKind {
    fn from_content_type(content_type: &str) -> Self {
        let essence = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if matches!(essence.as_str(), "text/html" | "application/xhtml+xml") {
            return Self::Html;
        }
        if essence.starts_with("text/")
            || matches!(
                essence.as_str(),
                "application/json"
                    | "application/xml"
                    | "application/javascript"
                    | "application/x-javascript"
                    | "application/x-www-form-urlencoded"
            )
            || essence.ends_with("+json")
            || essence.ends_with("+xml")
        {
            Self::Text
        } else {
            Self::Binary
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{net::SocketAddr, sync::Arc};

    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    use super::*;

    #[test]
    fn validates_url_and_replaces_description_placeholders() {
        let parameters =
            parse_parameters(&json!({"url": "http://example.com/docs?q=1#section"}), true).unwrap();
        assert_eq!(
            parameters.request_url.as_str(),
            "https://example.com/docs?q=1"
        );
        assert!(
            parse_parameters(&json!({"url": "https://example.com/a\n伪造审批文本"}), true).is_err()
        );
        assert!(parse_parameters(&json!({"url": "file:///tmp/a"}), true).is_err());
        assert!(
            parse_parameters(&json!({"url": "https://user:pass@example.com/a"}), true).is_err()
        );
        assert!(parse_parameters(&json!({"url": "a", "other": 1}), true).is_err());

        let description = web_fetch().description;
        assert!(!description.contains("{{"));
        assert!(description.contains("前 100 行"));
        assert!(description.contains("1000 个字符"));
        assert!(description.contains("第 98 行"));
        assert!(description.contains("第 99 行"));
        assert!(description.contains("第 100 行"));
    }

    #[tokio::test]
    async fn valid_calls_require_approval() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let Interaction::Approval { message } = interact(
            system,
            "agent".to_owned(),
            &json!({"url": "https://example.com/private?q=value"}),
        )
        .unwrap() else {
            panic!("web_fetch must request approval");
        };
        assert!(message.contains("https://example.com/private?q=value"));
        assert!(message.contains("提示词注入"));
    }

    #[derive(Clone)]
    struct TestResponse {
        path: String,
        status: &'static str,
        content_type: Option<&'static str>,
        location: Option<String>,
        body: Vec<u8>,
        required_accept: Option<&'static str>,
    }

    impl TestResponse {
        fn text(path: &str, content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
            Self {
                path: path.to_owned(),
                status: "200 OK",
                content_type: Some(content_type),
                location: None,
                body: body.into(),
                required_accept: None,
            }
        }

        fn require_accept(mut self, accept: &'static str) -> Self {
            self.required_accept = Some(accept);
            self
        }

        fn redirect(path: &str, location: &str) -> Self {
            Self {
                path: path.to_owned(),
                status: "302 Found",
                content_type: None,
                location: Some(location.to_owned()),
                body: Vec::new(),
                required_accept: None,
            }
        }
    }

    async fn spawn_server(responses: Vec<TestResponse>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let responses = Arc::new(responses);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let responses = responses.clone();
                tokio::spawn(async move {
                    let _ = respond(stream, responses).await;
                });
            }
        });
        address
    }

    async fn respond(
        mut stream: TcpStream,
        responses: Arc<Vec<TestResponse>>,
    ) -> Result<(), std::io::Error> {
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            let read = stream.read(&mut buffer).await?;
            if read == 0 {
                return Ok(());
            }
            request.extend_from_slice(&buffer[..read]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let request_text = String::from_utf8_lossy(&request);
        let path = request_text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("/");
        let accept = request_text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("accept")
                .then(|| value.trim().trim_end_matches('\r'))
        });
        let response = responses.iter().find(|response| response.path == path);
        let (status, content_type, location, body) = match response {
            Some(response)
                if response.required_accept.is_some_and(|required| {
                    accept.is_none_or(|accept| {
                        !accept.split(',').any(|value| {
                            value
                                .split(';')
                                .next()
                                .is_some_and(|value| value.trim().eq_ignore_ascii_case(required))
                        })
                    })
                }) =>
            {
                (
                    "404 Not Found",
                    Some("text/plain"),
                    None,
                    b"unacceptable".as_slice(),
                )
            }
            Some(response) => (
                response.status,
                response.content_type,
                response.location.as_deref(),
                response.body.as_slice(),
            ),
            None => (
                "404 Not Found",
                Some("text/plain"),
                None,
                b"missing".as_slice(),
            ),
        };
        let mut headers = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(content_type) = content_type {
            headers.push_str(&format!("Content-Type: {content_type}\r\n"));
        }
        if let Some(location) = location {
            headers.push_str(&format!("Location: {location}\r\n"));
        }
        headers.push_str("\r\n");
        stream.write_all(headers.as_bytes()).await?;
        stream.write_all(body).await?;
        stream.shutdown().await
    }

    async fn execute(directory: &Path, url: &str) -> Result<RawToolResult, String> {
        let parameters = parse_parameters(&json!({"url": url}), false).unwrap();
        execute_with_directory(parameters, CancellationToken::new(), directory)
            .await
            .expect("the tool must not be cancelled")
    }

    fn cache_path(result: &RawToolResult) -> PathBuf {
        result
            .text
            .lines()
            .find_map(|line| line.strip_prefix("缓存文件路径： "))
            .map(PathBuf::from)
            .expect("the result must contain a cache path")
    }

    #[tokio::test]
    async fn records_redirects_and_caches_sanitized_html_with_warnings() {
        let address = spawn_server(vec![
            TestResponse::redirect("/start", "/next"),
            TestResponse::redirect("/next", "/page.html"),
            TestResponse::text(
                "/page.html",
                "text/html; charset=utf-8",
                r#"<!doctype html><html><head><style>bad()</style></head><body><!--comment--><div id="x" class="y"><h1>标题</h1><script>bad()</script><a href="javascript:bad()">坏</a><a href="/safe">安全</a></div></body></html>"#,
            )
            .require_accept("text/html"),
        ])
        .await;
        let directory = tempfile::tempdir().unwrap();
        let result = execute(directory.path(), &format!("http://{address}/start"))
            .await
            .unwrap();
        assert!(
            result
                .text
                .contains(&format!("初始地址： http://{address}/start"))
        );
        assert!(
            result
                .text
                .contains(&format!("重定向： http://{address}/next"))
        );
        assert!(
            result
                .text
                .contains(&format!("重定向： http://{address}/page.html"))
        );
        assert!(
            result
                .text
                .contains(&format!("最终地址： http://{address}/page.html"))
        );
        assert!(result.text.contains(INTERNET_CONTENT_START));
        assert!(result.text.contains(INTERNET_CONTENT_END));
        assert!(!result.text.contains("bad()"));
        assert!(result.text.contains(r#"<a href="/safe">安全</a>"#));

        let path = cache_path(&result);
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            format!("127.0.0.1_{}-page.html", address.port())
        );
        let cached = tokio::fs::read_to_string(path).await.unwrap();
        assert!(cached.starts_with(&format!("{INTERNET_CONTENT_START}\n")));
        assert!(cached.ends_with(INTERNET_CONTENT_END));
        assert!(!cached.contains("comment"));
        assert!(!cached.contains("id="));
    }

    #[tokio::test]
    async fn binary_and_non_utf8_text_keep_original_bytes_without_visible_preview() {
        let address = spawn_server(vec![
            TestResponse::text(
                "/file.bin",
                "application/octet-stream",
                [0_u8, 255, 1, 2].as_slice(),
            ),
            TestResponse::text(
                "/legacy.txt",
                "text/plain",
                [0xff_u8, 0xfe, 0, 1].as_slice(),
            ),
            TestResponse::text(
                "/legacy.html",
                "text/html",
                [0xff_u8, 0xfe, 0, 1].as_slice(),
            ),
        ])
        .await;
        let directory = tempfile::tempdir().unwrap();
        for (path, expected) in [
            ("file.bin", vec![0, 255, 1, 2]),
            ("legacy.txt", vec![0xff, 0xfe, 0, 1]),
            ("legacy.html", vec![0xff, 0xfe, 0, 1]),
        ] {
            let result = execute(directory.path(), &format!("http://{address}/{path}"))
                .await
                .unwrap();
            assert!(result.text.contains("没有可见文本"));
            assert!(!result.text.contains(INTERNET_CONTENT_START));
            assert_eq!(
                tokio::fs::read(cache_path(&result)).await.unwrap(),
                expected
            );
        }
    }

    #[tokio::test]
    async fn too_many_redirects_reports_the_collected_chain() {
        let responses = (0..=MAX_REDIRECTS)
            .map(|index| TestResponse::redirect(&format!("/{index}"), &format!("/{}", index + 1)))
            .collect();
        let address = spawn_server(responses).await;
        let directory = tempfile::tempdir().unwrap();
        let error = match execute(directory.path(), &format!("http://{address}/0")).await {
            Ok(_) => panic!("redirect loop must fail"),
            Err(error) => error,
        };
        assert!(error.contains("重定向次数过多，工具调用已终止"));
        assert!(!error.contains("最终地址："));
        assert!(error.contains(&format!("重定向： http://{address}/{}", MAX_REDIRECTS + 1)));
    }

    #[tokio::test]
    async fn cancellation_stops_before_network_access() {
        let directory = tempfile::tempdir().unwrap();
        let parameters = parse_parameters(&json!({"url": "http://127.0.0.1:9/"}), false).unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            execute_with_directory(parameters, cancel, directory.path())
                .await
                .is_none()
        );
    }
}
