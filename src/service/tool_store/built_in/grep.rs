use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkFinish, SinkMatch};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction, no_preflight,
        resolve_agent_path, text_error, text_result,
    },
};

use super::search::{
    DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT, PathPattern, SEARCH_TIMEOUT, parse_limit,
    run_blocking_search, walk,
};

const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_LINE_CHARS: usize = 2000;

pub fn grep() -> ToolDefinition {
    ToolDefinition {
        name: "grep".to_owned(),
        description: crate::service::prompt::render_template(
            "tool_store/built_in/grep.md",
            include_str!("./grep.md"),
            minijinja::context! {
                default_limit => DEFAULT_SEARCH_LIMIT,
                max_limit => MAX_SEARCH_LIMIT,
                max_file_size => format_file_size(MAX_FILE_BYTES),
                max_line_chars => MAX_LINE_CHARS,
                search_timeout_minutes => SEARCH_TIMEOUT.as_secs() / 60,
            },
        ),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要搜索的正则表达式或字面文本"
                },
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要搜索的文件或目录的相对路径或绝对路径，默认为当前工作目录"
                },
                "include": {
                    "type": "string",
                    "minLength": 1,
                    "description": "只搜索匹配该 glob 模式的文件，例如 \"*.rs\" 或 \"*.{ts,tsx}\""
                },
                "literal": {
                    "type": "boolean",
                    "description": "是否把 pattern 当作字面文本而不是正则表达式，默认为 false"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_SEARCH_LIMIT,
                    "description": "最多返回的匹配行数，默认为 100"
                }
            },
            "required": ["pattern"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact: no_interaction,
        approval_path: None,
        preflight: no_preflight,
    }
}

fn exec(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecOutcome {
    ToolExecOutcome::Sync(Box::pin(exec_async_with_agent(
        system, agent_id, parameters, cancel,
    )))
}

struct GrepParameters {
    pattern: String,
    path: Option<String>,
    include: Option<String>,
    literal: bool,
    limit: usize,
}

fn parse_parameters(parameters: &Value) -> Result<GrepParameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters.keys().find(|name| {
        !matches!(
            name.as_str(),
            "pattern" | "path" | "include" | "literal" | "limit"
        )
    }) {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }

    let pattern = match parameters.get("pattern") {
        Some(Value::String(pattern)) if !pattern.is_empty() => pattern.clone(),
        _ => return Err("参数 pattern 非法，pattern 必须是非空字符串".to_owned()),
    };
    let path = optional_non_empty_string(parameters, "path")?;
    let include = optional_non_empty_string(parameters, "include")?;
    let literal = optional_bool(parameters, "literal", false)?;
    let limit = parse_limit(parameters)?;
    Ok(GrepParameters {
        pattern,
        path,
        include,
        literal,
        limit,
    })
}

fn optional_non_empty_string(
    parameters: &Map<String, Value>,
    name: &str,
) -> Result<Option<String>, String> {
    match parameters.get(name) {
        None => Ok(None),
        Some(Value::String(value)) if !value.is_empty() => Ok(Some(value.clone())),
        Some(_) => Err(format!("参数 {name} 非法，{name} 必须是非空字符串")),
    }
}

fn optional_bool(
    parameters: &Map<String, Value>,
    name: &str,
    default: bool,
) -> Result<bool, String> {
    match parameters.get(name) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("参数 {name} 非法，{name} 必须是布尔值")),
    }
}

async fn exec_async_with_agent(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let parameters = match parse_parameters(&parameters) {
        Ok(parameters) => parameters,
        Err(error) => return text_error(error),
    };
    let matcher = match build_matcher(&parameters) {
        Ok(matcher) => matcher,
        Err(error) => return text_error(error),
    };
    let include = match parameters.include.as_deref() {
        Some(include) => match PathPattern::new(include) {
            Ok(include) => Some(include),
            Err(error) => return text_error(format!("参数 include 非法，{error}")),
        },
        None => None,
    };
    let root = match resolve_agent_path(
        &system,
        &agent_id,
        parameters.path.as_deref().map(Path::new),
    )
    .await
    {
        Ok(root) => root,
        Err(error) => return text_error(error),
    };
    let target = match search_target(root, parameters.path.as_deref()).await {
        Ok(target) => target,
        Err(error) => return text_error(error),
    };
    let limit = parameters.limit;

    let result = run_blocking_search(cancel, move |cancel, deadline| {
        search(target, &matcher, include.as_ref(), limit, &cancel, deadline)
    })
    .await;
    match result {
        Ok(None) => None,
        Ok(Some((matches, timed_out))) => text_result(render_matches(matches, limit, timed_out)),
        Err(error) => text_error(error),
    }
}

fn build_matcher(parameters: &GrepParameters) -> Result<RegexMatcher, String> {
    RegexMatcherBuilder::new()
        .fixed_strings(parameters.literal)
        .build(&parameters.pattern)
        .map_err(|error| format!("参数 pattern 非法，无法解析正则表达式：{error}"))
}

/// 搜索目标：目录会递归遍历，文件只搜索该文件
enum GrepTarget {
    Directory(PathBuf),
    File(PathBuf),
}

async fn search_target(root: PathBuf, display: Option<&str>) -> Result<GrepTarget, String> {
    let display = display.unwrap_or(".");
    let metadata = match tokio::fs::metadata(&root).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("路径{display}不存在"));
        }
        Err(error) => return Err(format!("读取路径{display}的元数据失败：{error}")),
    };
    if metadata.is_dir() {
        Ok(GrepTarget::Directory(root))
    } else if metadata.is_file() {
        Ok(GrepTarget::File(root))
    } else {
        Err(format!("路径{display}不是文件或目录"))
    }
}

struct GrepMatch {
    path: PathBuf,
    line: usize,
    text: String,
}

fn search(
    target: GrepTarget,
    matcher: &RegexMatcher,
    include: Option<&PathPattern>,
    limit: usize,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Option<Result<(Vec<GrepMatch>, bool), String>> {
    let mut searcher = build_searcher();
    let mut matches = Vec::new();
    match target {
        GrepTarget::Directory(root) => {
            for entry in walk(&root) {
                if cancel.is_cancelled() {
                    return None;
                }
                if Instant::now() >= deadline {
                    return Some(Ok((matches, true)));
                }
                let Ok(entry) = entry else {
                    continue;
                };
                if !entry
                    .file_type()
                    .is_some_and(|file_type| file_type.is_file())
                {
                    continue;
                }
                if include.is_some_and(|include| !include.is_match(&root, entry.path())) {
                    continue;
                }
                if matches.len() > limit {
                    break;
                }
                // 多取一条匹配，用来判断结果是否被截断。
                let remaining = (limit + 1).saturating_sub(matches.len());
                if remaining == 0 {
                    break;
                }
                scan_file(
                    &mut searcher,
                    entry.path(),
                    matcher,
                    remaining,
                    cancel,
                    &mut matches,
                )?;
                if matches.len() > limit {
                    break;
                }
            }
        }
        GrepTarget::File(path) => {
            if cancel.is_cancelled() {
                return None;
            }
            if Instant::now() >= deadline {
                return Some(Ok((matches, true)));
            }
            let root = path.parent().unwrap_or_else(|| Path::new(""));
            if include.is_none_or(|include| include.is_match(root, &path)) {
                scan_file(
                    &mut searcher,
                    &path,
                    matcher,
                    limit + 1,
                    cancel,
                    &mut matches,
                )?;
            }
        }
    }
    Some(Ok((matches, false)))
}

fn build_searcher() -> Searcher {
    SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::quit(b'\0'))
        .build()
}

fn scan_file(
    searcher: &mut Searcher,
    path: &Path,
    matcher: &RegexMatcher,
    limit: usize,
    cancel: &CancellationToken,
    matches: &mut Vec<GrepMatch>,
) -> Option<()> {
    if cancel.is_cancelled() {
        return None;
    }
    let Ok(metadata) = std::fs::metadata(path) else {
        return Some(());
    };
    // 文件读取和逐行匹配由 grep-searcher 负责，这里只跳过非普通文件和过大的文件。
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Some(());
    }

    let mut sink = GrepSink {
        path,
        matcher,
        limit,
        cancel,
        matches: Vec::new(),
        binary: false,
        cancelled: false,
    };
    if searcher.search_path(matcher, path, &mut sink).is_err() {
        return Some(());
    }
    if sink.cancelled {
        return None;
    }
    if sink.binary {
        return Some(());
    }
    matches.extend(sink.matches);
    Some(())
}

/// grep-searcher 的结果接收器，负责收集匹配行并过滤二进制或非 UTF-8 文件
struct GrepSink<'a> {
    path: &'a Path,
    matcher: &'a RegexMatcher,
    limit: usize,
    cancel: &'a CancellationToken,
    matches: Vec<GrepMatch>,
    binary: bool,
    cancelled: bool,
}

impl Sink for GrepSink<'_> {
    type Error = std::io::Error;

    fn matched(&mut self, _searcher: &Searcher, mat: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
            return Ok(false);
        }
        let Some(line) = mat.lines().next() else {
            return Ok(true);
        };
        let Ok(line) = std::str::from_utf8(line) else {
            self.binary = true;
            return Ok(false);
        };
        let Some(line_number) = mat.line_number() else {
            return Ok(true);
        };
        let line = line.trim_end_matches(['\r', '\n']);
        let match_start = self
            .matcher
            .find(line.as_bytes())
            .expect("the regex matcher cannot fail")
            .map(|found| found.start())
            .unwrap_or(0);
        self.matches.push(GrepMatch {
            path: self.path.to_path_buf(),
            line: usize::try_from(line_number).unwrap_or(usize::MAX),
            text: line_preview(line, match_start),
        });
        Ok(self.matches.len() < self.limit)
    }

    fn binary_data(
        &mut self,
        _searcher: &Searcher,
        _binary_byte_offset: u64,
    ) -> Result<bool, Self::Error> {
        self.binary = true;
        Ok(false)
    }

    fn finish(&mut self, _searcher: &Searcher, finish: &SinkFinish) -> Result<(), Self::Error> {
        if finish.binary_byte_offset().is_some() {
            self.binary = true;
        }
        Ok(())
    }
}

/// 把过长的匹配行截断为第一个匹配位置附近的一段
fn line_preview(line: &str, match_start: usize) -> String {
    let total = line.chars().count();
    if total <= MAX_LINE_CHARS {
        return line.to_owned();
    }
    let match_char = line[..match_start].chars().count();
    let start = match_char.saturating_sub(MAX_LINE_CHARS / 2);
    let end = (start + MAX_LINE_CHARS).min(total);
    let start_byte = line
        .char_indices()
        .nth(start)
        .map(|(index, _)| index)
        .unwrap_or(line.len());
    let end_byte = line
        .char_indices()
        .nth(end)
        .map(|(index, _)| index)
        .unwrap_or(line.len());

    let mut preview = String::new();
    if start > 0 {
        preview.push('…');
    }
    preview.push_str(&line[start_byte..end_byte]);
    if end < total {
        preview.push('…');
    }
    preview
}

fn format_file_size(size: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if size.is_multiple_of(GB) {
        format!("{}GB", size / GB)
    } else if size.is_multiple_of(MB) {
        format!("{}MB", size / MB)
    } else {
        format!("{size} 字节")
    }
}

fn render_matches(mut matches: Vec<GrepMatch>, limit: usize, timed_out: bool) -> String {
    matches.truncate(limit);
    let reached_limit = matches.len() >= limit;

    let mut output = format!(
        "匹配行数： {}\n达到 limit ： {}\n是否超时： {}",
        matches.len(),
        if reached_limit { "是" } else { "否" },
        if timed_out { "是" } else { "否" },
    );
    let mut current: Option<&Path> = None;
    for found in &matches {
        if current != Some(found.path.as_path()) {
            output.push_str("\n\n# ");
            output.push_str(&found.path.to_string_lossy());
            current = Some(found.path.as_path());
        }
        output.push_str(&format!("\n{}: {}", found.line, found.text));
    }
    output
}

#[cfg(test)]
async fn exec_async(parameters: Value, cancel: CancellationToken) -> ToolExecResult {
    let system = System::new("sqlite::memory:").await.unwrap();
    exec_async_with_agent(system, "test-agent".to_owned(), parameters, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn execute(
        parameters: Value,
    ) -> Result<crate::service::tool_store::RawToolResult, String> {
        exec_async(parameters, CancellationToken::new())
            .await
            .expect("the tool must not be cancelled")
    }

    async fn execute_error(parameters: Value) -> String {
        match execute(parameters).await {
            Ok(_) => panic!("expected the tool to fail"),
            Err(error) => error,
        }
    }

    #[test]
    fn description_is_filled_from_search_constants() {
        let definition = grep();
        assert!(!definition.description.contains("{{"));
        assert!(
            definition
                .description
                .contains(&format_file_size(MAX_FILE_BYTES))
        );
        assert!(definition.description.contains(&MAX_LINE_CHARS.to_string()));
        assert!(
            definition
                .description
                .contains(&DEFAULT_SEARCH_LIMIT.to_string())
        );
        assert!(definition.description.contains("(?i)"));
        assert!(
            definition
                .description
                .contains(&format!("{} 分钟", SEARCH_TIMEOUT.as_secs() / 60))
        );
    }

    #[test]
    fn formats_file_sizes() {
        assert_eq!(format_file_size(MAX_FILE_BYTES), "1GB");
        assert_eq!(format_file_size(10 * 1024 * 1024), "10MB");
        assert_eq!(format_file_size(1024 * 1024 + 1), "1048577 字节");
    }

    #[tokio::test]
    async fn finds_matching_lines_with_numbers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.rs");
        tokio::fs::write(&path, "fn main() {}\nlet needle = 1;\nneedle + 1\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": path.to_string_lossy()
        }))
        .await
        .unwrap();
        assert_eq!(
            result.text,
            format!(
                "匹配行数： 2\n达到 limit ： 否\n是否超时： 否\n\n# {}\n2: let needle = 1;\n3: needle + 1",
                path.to_string_lossy()
            )
        );
    }

    #[tokio::test]
    async fn searches_directories_and_filters_by_include() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::create_dir(directory.path().join("src"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/main.rs"), "needle\n")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/main.txt"), "needle\n")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("ignored.rs"), "needle\n")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".hidden.rs"), "needle\n")
            .await
            .unwrap();
        tokio::fs::create_dir(directory.path().join(".git"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".git/config.rs"), "needle\n")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".gitignore"), "ignored.rs\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": directory.path().to_string_lossy(),
            "include": "*.rs"
        }))
        .await
        .unwrap();
        let text = result.text.replace('\\', "/");
        assert!(text.contains("src/main.rs"), "{}", result.text);
        assert!(!text.contains("src/main.txt"), "{}", result.text);
        assert!(!text.contains("ignored.rs"), "{}", result.text);
        assert!(text.contains(".hidden.rs"), "{}", result.text);
        assert!(!text.contains(".git/"), "{}", result.text);
    }

    #[tokio::test]
    async fn supports_literal_matching() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "Needle.x\nneedle.x\nNeedleX\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "Needle.x",
            "path": path.to_string_lossy(),
            "literal": true
        }))
        .await
        .unwrap();
        assert!(result.text.contains("1: Needle.x"), "{}", result.text);
        assert!(!result.text.contains("needle.x"), "{}", result.text);
        assert!(!result.text.contains("NeedleX"), "{}", result.text);
    }

    #[tokio::test]
    async fn supports_inline_case_insensitive_matching() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "Needle\nneedle\nnEeDlE\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "(?i)needle",
            "path": path.to_string_lossy()
        }))
        .await
        .unwrap();
        assert!(result.text.starts_with("匹配行数： 3"), "{}", result.text);
    }

    #[tokio::test]
    async fn reports_no_matches() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "nothing here\n").await.unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": path.to_string_lossy()
        }))
        .await
        .unwrap();
        assert_eq!(result.text, "匹配行数： 0\n达到 limit ： 否\n是否超时： 否");
    }

    #[tokio::test]
    async fn skips_binary_files() {
        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("binary.dat");
        tokio::fs::write(&binary, b"needle\0needle").await.unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": binary.to_string_lossy()
        }))
        .await
        .unwrap();
        assert_eq!(result.text, "匹配行数： 0\n达到 limit ： 否\n是否超时： 否");
    }

    #[tokio::test]
    async fn truncates_results_at_the_limit() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "needle\nneedle\nneedle\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": path.to_string_lossy(),
            "limit": 2
        }))
        .await
        .unwrap();
        assert!(
            result
                .text
                .starts_with("匹配行数： 2\n达到 limit ： 是\n是否超时： 否"),
            "{}",
            result.text
        );
        assert_eq!(
            result
                .text
                .lines()
                .filter(|line| line.ends_with(": needle"))
                .count(),
            2
        );
        assert!(!result.text.contains("3: needle"), "{}", result.text);
    }

    #[tokio::test]
    async fn reports_when_the_limit_is_reached_exactly() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        tokio::fs::write(&path, "needle\nneedle\n").await.unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": path.to_string_lossy(),
            "limit": 2
        }))
        .await
        .unwrap();
        assert!(
            result
                .text
                .starts_with("匹配行数： 2\n达到 limit ： 是\n是否超时： 否"),
            "{}",
            result.text
        );
    }

    #[tokio::test]
    async fn rejects_invalid_parameters() {
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "" })).await,
            "参数 pattern 非法，pattern 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "x", "unknown": true })).await,
            "参数 unknown 非法，不支持该参数"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "x", "include": "" })).await,
            "参数 include 非法，include 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "x", "literal": "yes" })).await,
            "参数 literal 非法，literal 必须是布尔值"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "x", "case_sensitive": false })).await,
            "参数 case_sensitive 非法，不支持该参数"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "x", "limit": 0 })).await,
            format!("参数 limit 非法，limit 必须是 1 到 {MAX_SEARCH_LIMIT} 之间的整数")
        );
        let error = execute_error(json!({ "pattern": "(", "path": "." })).await;
        assert!(
            error.starts_with("参数 pattern 非法，无法解析正则表达式："),
            "{error}"
        );
    }

    #[tokio::test]
    async fn reports_missing_paths_and_invalid_includes() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        assert_eq!(
            execute_error(json!({
                "pattern": "x",
                "path": missing.to_string_lossy()
            }))
            .await,
            format!("路径{}不存在", missing.to_string_lossy())
        );
        let error = execute_error(json!({
            "pattern": "x",
            "path": directory.path().to_string_lossy(),
            "include": "["
        }))
        .await;
        assert!(error.starts_with("参数 include 非法，"), "{error}");
        assert!(error.contains('['), "{error}");
    }

    #[tokio::test]
    async fn cancellation_wins_over_searching() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            exec_async(json!({ "pattern": "needle", "path": "." }), cancel)
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn skips_non_utf8_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("invalid.txt");
        tokio::fs::write(&path, b"needle\xFF\n").await.unwrap();

        let result = execute(json!({
            "pattern": "needle",
            "path": path.to_string_lossy()
        }))
        .await
        .unwrap();
        assert_eq!(result.text, "匹配行数： 0\n达到 limit ： 否\n是否超时： 否");
    }

    #[test]
    fn a_past_deadline_returns_partial_results() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.txt");
        std::fs::write(&path, "needle\n").unwrap();
        let parameters = GrepParameters {
            pattern: "needle".to_owned(),
            path: None,
            include: None,
            literal: false,
            limit: DEFAULT_SEARCH_LIMIT,
        };
        let matcher = build_matcher(&parameters).unwrap();
        let result = search(
            GrepTarget::File(path),
            &matcher,
            None,
            DEFAULT_SEARCH_LIMIT,
            &CancellationToken::new(),
            Instant::now() - std::time::Duration::from_secs(1),
        );
        let Some(Ok((matches, timed_out))) = result else {
            panic!("expected a partial search result");
        };
        assert!(timed_out);
        assert!(matches.is_empty());
    }

    #[test]
    fn timed_out_results_are_marked_as_partial() {
        let matches = vec![GrepMatch {
            path: PathBuf::from("sample.txt"),
            line: 2,
            text: "needle".to_owned(),
        }];
        let output = render_matches(matches, DEFAULT_SEARCH_LIMIT, true);
        assert!(
            output.starts_with("匹配行数： 1\n达到 limit ： 否\n是否超时： 是"),
            "{output}"
        );
        assert!(output.contains("# sample.txt"), "{output}");
        assert!(output.contains("\n2: needle"), "{output}");

        let output = render_matches(Vec::new(), DEFAULT_SEARCH_LIMIT, true);
        assert_eq!(output, "匹配行数： 0\n达到 limit ： 否\n是否超时： 是");
    }

    #[test]
    fn long_lines_are_previewed_around_the_first_match() {
        let line = format!("{}{}{}", "a".repeat(1500), "needle", "b".repeat(1500));
        let preview = line_preview(&line, 1500);
        assert!(preview.starts_with('…'), "{preview}");
        assert!(preview.ends_with('…'), "{preview}");
        assert!(preview.contains("needle"), "{}", preview.len());
        assert!(preview.chars().count() <= MAX_LINE_CHARS + 2);
    }
}
