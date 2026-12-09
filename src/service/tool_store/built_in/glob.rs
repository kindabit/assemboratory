use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    System,
    service::tool_store::{
        ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction, no_preflight,
        resolve_agent_path, text_error, text_result,
    },
};

use super::search::{
    DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT, PathPattern, SEARCH_TIMEOUT_NOTE, parse_limit,
    run_blocking_search, walk,
};

pub fn glob() -> ToolDefinition {
    ToolDefinition {
        name: "glob".to_owned(),
        description: crate::service::prompt::render_template(
            "tool_store/built_in/glob.md",
            include_str!("./glob.md"),
            minijinja::context! {
                default_limit => DEFAULT_SEARCH_LIMIT,
                max_limit => MAX_SEARCH_LIMIT,
            },
        ),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要匹配的 glob 模式，例如 \"**/*.rs\" 或 \"src/**/*.toml\""
                },
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "查找目录的相对路径或绝对路径，默认为当前工作目录"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_SEARCH_LIMIT,
                    "description": "最多返回的文件数量，默认为 100"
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

struct GlobParameters {
    pattern: String,
    path: Option<String>,
    limit: usize,
}

fn parse_parameters(parameters: &Value) -> Result<GlobParameters, String> {
    let Some(parameters) = parameters.as_object() else {
        return Err("参数非法，工具参数必须是 JSON 对象".to_owned());
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "pattern" | "path" | "limit"))
    {
        return Err(format!("参数 {name} 非法，不支持该参数"));
    }

    let pattern = match parameters.get("pattern") {
        Some(Value::String(pattern)) if !pattern.is_empty() => pattern.clone(),
        _ => return Err("参数 pattern 非法，pattern 必须是非空字符串".to_owned()),
    };
    let path = match parameters.get("path") {
        None => None,
        Some(Value::String(path)) if !path.is_empty() => Some(path.clone()),
        Some(_) => return Err("参数 path 非法，path 必须是非空字符串".to_owned()),
    };
    let limit = parse_limit(parameters)?;
    Ok(GlobParameters {
        pattern,
        path,
        limit,
    })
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
    let GlobParameters {
        pattern,
        path,
        limit,
    } = match parse_parameters(&parameters) {
        Ok(parameters) => parameters,
        Err(error) => return text_error(error),
    };
    let pattern = match PathPattern::new(&pattern) {
        Ok(pattern) => pattern,
        Err(error) => return text_error(format!("参数 pattern 非法，{error}")),
    };
    let root = match resolve_agent_path(&system, &agent_id, path.as_deref().map(Path::new)).await {
        Ok(root) => root,
        Err(error) => return text_error(error),
    };
    let root = match directory_root(root, path.as_deref()).await {
        Ok(root) => root,
        Err(error) => return text_error(error),
    };

    let result = run_blocking_search(cancel, move |cancel, deadline| {
        let mut files = Vec::new();
        for entry in walk(&root) {
            if cancel.is_cancelled() {
                return None;
            }
            if Instant::now() >= deadline {
                return Some(Ok((files, true)));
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
            if pattern.is_match(&root, entry.path()) {
                files.push(entry.into_path());
                if files.len() > limit {
                    break;
                }
            }
        }
        Some(Ok((files, false)))
    })
    .await;

    match result {
        Ok(None) => None,
        Ok(Some((files, timed_out))) => text_result(render_files(files, limit, timed_out)),
        Err(error) => text_error(error),
    }
}

async fn directory_root(root: PathBuf, display: Option<&str>) -> Result<PathBuf, String> {
    let display = display.unwrap_or(".");
    let metadata = match tokio::fs::metadata(&root).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("路径{display}不存在"));
        }
        Err(error) => return Err(format!("读取路径{display}的元数据失败：{error}")),
    };
    if metadata.is_dir() {
        Ok(root)
    } else {
        Err(format!("路径{display}不是目录"))
    }
}

fn render_files(mut files: Vec<PathBuf>, limit: usize, timed_out: bool) -> String {
    let truncated = files.len() > limit;
    files.truncate(limit);
    if files.is_empty() {
        let mut output = "未找到匹配的文件".to_owned();
        if timed_out {
            output.push_str("\n\n");
            output.push_str(SEARCH_TIMEOUT_NOTE);
        }
        return output;
    }

    let mut output = files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    if truncated {
        output.push_str(&format!(
            "\n\n（结果已截断：只显示前 {limit} 个文件，请使用更精确的 pattern 或 path 缩小范围）"
        ));
    }
    if timed_out {
        output.push_str("\n\n");
        output.push_str(SEARCH_TIMEOUT_NOTE);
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

    fn normalized(text: &str) -> String {
        text.replace('\\', "/")
    }

    #[test]
    fn description_is_filled_from_search_constants() {
        let definition = glob();
        assert!(!definition.description.contains("{{"));
        assert!(
            definition
                .description
                .contains(&DEFAULT_SEARCH_LIMIT.to_string())
        );
        assert!(
            definition
                .description
                .contains(&MAX_SEARCH_LIMIT.to_string())
        );
    }

    #[test]
    fn timed_out_results_are_marked_as_partial() {
        let output = render_files(vec![PathBuf::from("a.rs")], DEFAULT_SEARCH_LIMIT, true);
        assert!(output.contains("a.rs"), "{output}");
        assert!(output.contains(SEARCH_TIMEOUT_NOTE), "{output}");

        let output = render_files(Vec::new(), DEFAULT_SEARCH_LIMIT, true);
        assert!(output.contains("未找到匹配的文件"), "{output}");
        assert!(output.contains(SEARCH_TIMEOUT_NOTE), "{output}");
    }

    #[tokio::test]
    async fn finds_files_recursively_and_skips_ignored_files() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::create_dir(directory.path().join("src"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("lib.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/main.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/main.txt"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("ignored.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".hidden.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".gitignore"), "ignored.rs\n")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "*.rs",
            "path": directory.path().to_string_lossy()
        }))
        .await
        .unwrap();
        assert!(
            normalized(&result.text).contains(&normalized(
                &directory.path().join("lib.rs").to_string_lossy()
            )),
            "{}",
            result.text
        );
        assert!(
            normalized(&result.text).contains(&normalized(
                &directory.path().join("src/main.rs").to_string_lossy()
            )),
            "{}",
            result.text
        );
        assert!(!result.text.contains("main.txt"), "{}", result.text);
        assert!(!result.text.contains("ignored.rs"), "{}", result.text);
        assert!(result.text.contains(".hidden.rs"), "{}", result.text);
    }

    #[tokio::test]
    async fn includes_hidden_files_and_directories() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::create_dir(directory.path().join(".hidden_dir"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".hidden.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".hidden_dir/inside.rs"), "")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "*.rs",
            "path": directory.path().to_string_lossy()
        }))
        .await
        .unwrap();
        assert!(result.text.contains(".hidden.rs"), "{}", result.text);
        assert!(result.text.contains("inside.rs"), "{}", result.text);
    }

    #[tokio::test]
    async fn supports_path_patterns_and_never_enters_git() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::create_dir_all(directory.path().join("src/deep"))
            .await
            .unwrap();
        tokio::fs::create_dir_all(directory.path().join(".git"))
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/lib.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join("src/deep/main.rs"), "")
            .await
            .unwrap();
        tokio::fs::write(directory.path().join(".git/config.rs"), "")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "src/**/*.rs",
            "path": directory.path().to_string_lossy()
        }))
        .await
        .unwrap();
        let text = normalized(&result.text);
        assert!(text.contains("src/lib.rs"), "{}", result.text);
        assert!(text.contains("src/deep/main.rs"), "{}", result.text);
        assert!(!text.contains(".git"), "{}", result.text);
    }

    #[tokio::test]
    async fn reports_no_files() {
        let directory = tempfile::tempdir().unwrap();
        tokio::fs::write(directory.path().join("sample.txt"), "")
            .await
            .unwrap();

        let result = execute(json!({
            "pattern": "*.rs",
            "path": directory.path().to_string_lossy()
        }))
        .await
        .unwrap();
        assert_eq!(result.text, "未找到匹配的文件");
    }

    #[tokio::test]
    async fn truncates_results_at_the_limit() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["a.rs", "b.rs", "c.rs"] {
            tokio::fs::write(directory.path().join(name), "")
                .await
                .unwrap();
        }

        let result = execute(json!({
            "pattern": "*.rs",
            "path": directory.path().to_string_lossy(),
            "limit": 2
        }))
        .await
        .unwrap();
        assert!(result.text.contains("结果已截断"), "{}", result.text);
        assert_eq!(
            result
                .text
                .lines()
                .filter(|line| line.ends_with(".rs"))
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn rejects_invalid_parameters_and_paths() {
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "" })).await,
            "参数 pattern 非法，pattern 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "*", "unknown": true })).await,
            "参数 unknown 非法，不支持该参数"
        );
        assert_eq!(
            execute_error(json!({ "pattern": "*", "hidden": true })).await,
            "参数 hidden 非法，不支持该参数"
        );
        let error = execute_error(json!({ "pattern": "[", "path": "." })).await;
        assert!(error.starts_with("参数 pattern 非法，"), "{error}");
        assert!(error.contains('['), "{error}");

        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        assert_eq!(
            execute_error(json!({
                "pattern": "*",
                "path": missing.to_string_lossy()
            }))
            .await,
            format!("路径{}不存在", missing.to_string_lossy())
        );

        let file = directory.path().join("sample.txt");
        tokio::fs::write(&file, "").await.unwrap();
        assert_eq!(
            execute_error(json!({
                "pattern": "*",
                "path": file.to_string_lossy()
            }))
            .await,
            format!("路径{}不是目录", file.to_string_lossy())
        );
    }

    #[tokio::test]
    async fn cancellation_wins_over_searching() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            exec_async(json!({ "pattern": "*", "path": "." }), cancel)
                .await
                .is_none()
        );
    }
}
