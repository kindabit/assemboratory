//! grep 与 glob 共用的文件遍历、glob 匹配和阻塞搜索调度工具

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use globset::{GlobBuilder, GlobMatcher};
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

pub(super) const DEFAULT_SEARCH_LIMIT: usize = 100;
pub(super) const MAX_SEARCH_LIMIT: u64 = 1000;
pub(super) const SEARCH_TIMEOUT: Duration = Duration::from_secs(3 * 60);

/// 一个已经编译好的路径匹配模式
pub(super) struct PathPattern {
    matcher: GlobMatcher,
    target: MatchTarget,
}

enum MatchTarget {
    FileName,
    RelativePath,
    AbsolutePath,
}

impl PathPattern {
    /// 不含路径分隔符时匹配文件名，否则匹配相对于搜索目录的路径
    pub(super) fn new(pattern: &str) -> Result<Self, String> {
        if pattern.is_empty() {
            return Err("glob 模式不能为空".to_owned());
        }
        let pattern = strip_current_dir(pattern);
        let target = if Path::new(pattern).is_absolute() {
            MatchTarget::AbsolutePath
        } else if contains_separator(pattern) {
            MatchTarget::RelativePath
        } else {
            MatchTarget::FileName
        };
        let matcher = GlobBuilder::new(pattern)
            .literal_separator(true)
            .case_insensitive(cfg!(windows))
            .build()
            .map_err(|error| format!("“{pattern}”不是合法的 glob 模式：{error}"))?
            .compile_matcher();
        Ok(Self { matcher, target })
    }

    pub(super) fn is_match(&self, root: &Path, path: &Path) -> bool {
        match self.target {
            MatchTarget::FileName => path
                .file_name()
                .is_some_and(|name| self.matcher.is_match(Path::new(name))),
            MatchTarget::RelativePath => path
                .strip_prefix(root)
                .is_ok_and(|relative| self.matcher.is_match(relative)),
            MatchTarget::AbsolutePath => self.matcher.is_match(path),
        }
    }
}

fn contains_separator(pattern: &str) -> bool {
    pattern.contains('/') || (cfg!(windows) && pattern.contains('\\'))
}

fn strip_current_dir(mut pattern: &str) -> &str {
    while let Some(rest) = pattern.strip_prefix("./") {
        pattern = rest;
    }
    #[cfg(windows)]
    while let Some(rest) = pattern.strip_prefix(".\\") {
        pattern = rest;
    }
    pattern
}

/// 构造一个遵循 .gitignore 和 .ignore、跳过 .git 目录的遍历器
///
/// 不跳过隐藏文件；无论是否隐藏，都不会进入 .git 目录。
pub(super) fn walk(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .standard_filters(true)
        .require_git(false)
        .hidden(false)
        .follow_links(false)
        .filter_entry(|entry| {
            entry.depth() == 0 || entry.file_name() != std::ffi::OsStr::new(".git")
        })
        .build()
}

/// 解析 path 参数并转换为绝对路径，省略时使用当前工作目录
pub(super) fn resolve_path(path: Option<&str>) -> Result<PathBuf, String> {
    match path {
        Some(path) => std::path::absolute(Path::new(path))
            .map_err(|error| format!("解析路径{path}失败：{error}")),
        None => std::env::current_dir().map_err(|error| format!("获取当前工作目录失败：{error}")),
    }
}

/// 在 Future 被 drop 时取消内部搜索令牌
struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// 搜索超时后附加在输出末尾的说明
pub(super) const SEARCH_TIMEOUT_NOTE: &str =
    "（搜索超时：以上仅为部分结果，请使用更精确的 path 或 pattern 缩小范围）";

/// 在阻塞线程池中执行搜索，并统一处理取消
///
/// 搜索函数返回 [`None`] 表示它观察到了取消；外层取消时本函数也返回 [`Ok(None)`]。
/// 超时由搜索函数自己在安全的边界检查：开始处理一个新文件之前检查 deadline；
/// 一旦开始处理一个文件，就不会在文件内部再检查超时。超时时应返回已经得到的结果并把它标记为不完整。
pub(super) async fn run_blocking_search<T>(
    cancel: CancellationToken,
    search: impl FnOnce(CancellationToken, Instant) -> Option<Result<T, String>> + Send + 'static,
) -> Result<Option<T>, String>
where
    T: Send + 'static,
{
    let search_cancel = CancellationToken::new();
    let task_cancel = search_cancel.clone();
    let deadline = Instant::now() + SEARCH_TIMEOUT;
    let mut task = tokio::task::spawn_blocking(move || search(task_cancel, deadline));
    // 外层 Future 被直接 drop 时也要让阻塞搜索尽快停下。
    let _cancel_on_drop = CancelOnDrop(search_cancel.clone());

    tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            search_cancel.cancel();
            Ok(None)
        }
        result = &mut task => match result {
            Ok(result) => result.transpose(),
            Err(error) => Err(format!("搜索任务异常退出：{error}")),
        },
    }
}

/// 解析可选的 limit 参数
pub(super) fn parse_limit(parameters: &Map<String, Value>) -> Result<usize, String> {
    let Some(value) = parameters.get("limit") else {
        return Ok(DEFAULT_SEARCH_LIMIT);
    };
    let Some(limit) = value
        .as_u64()
        .filter(|limit| (1..=MAX_SEARCH_LIMIT).contains(limit))
    else {
        return Err(format!(
            "参数 limit 非法，limit 必须是 1 到 {MAX_SEARCH_LIMIT} 之间的整数"
        ));
    };
    Ok(usize::try_from(limit).expect("the search limit must fit usize"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(pattern: &PathPattern, root: &str, path: &str) -> bool {
        pattern.is_match(Path::new(root), Path::new(path))
    }

    #[test]
    fn patterns_without_separators_match_file_names_anywhere() {
        let pattern = PathPattern::new("*.rs").unwrap();
        assert!(matched(&pattern, "/project", "/project/lib.rs"));
        assert!(matched(&pattern, "/project", "/project/src/main.rs"));
        assert!(!matched(&pattern, "/project", "/project/src/main.go"));
    }

    #[test]
    fn patterns_with_separators_match_paths_relative_to_the_root() {
        let pattern = PathPattern::new("src/**/*.rs").unwrap();
        assert!(matched(&pattern, "/project", "/project/src/main.rs"));
        assert!(matched(&pattern, "/project", "/project/src/deep/main.rs"));
        assert!(!matched(&pattern, "/project", "/project/tests/main.rs"));
    }

    #[test]
    fn double_star_matches_a_single_level() {
        let pattern = PathPattern::new("**/*.rs").unwrap();
        assert!(matched(&pattern, "/project", "/project/lib.rs"));
        assert!(matched(&pattern, "/project", "/project/src/lib.rs"));
    }

    #[test]
    fn current_directory_prefixes_are_ignored() {
        let pattern = PathPattern::new("./src/*.rs").unwrap();
        assert!(matched(&pattern, "/project", "/project/src/lib.rs"));
        assert!(!matched(&pattern, "/project", "/project/src/deep/lib.rs"));
    }

    #[test]
    fn invalid_patterns_are_reported() {
        assert!(PathPattern::new("[").is_err());
        assert!(PathPattern::new("").is_err());
    }

    #[test]
    fn limits_default_and_reject_values_out_of_range() {
        assert_eq!(parse_limit(&Map::new()).unwrap(), DEFAULT_SEARCH_LIMIT);
        let mut parameters = Map::new();
        parameters.insert("limit".to_owned(), Value::from(1));
        assert_eq!(parse_limit(&parameters).unwrap(), 1);
        parameters.insert("limit".to_owned(), Value::from(0));
        assert!(parse_limit(&parameters).is_err());
        parameters.insert("limit".to_owned(), Value::from(MAX_SEARCH_LIMIT + 1));
        assert!(parse_limit(&parameters).is_err());
        parameters.insert("limit".to_owned(), Value::from("100"));
        assert!(parse_limit(&parameters).is_err());
    }

    #[test]
    fn search_timeout_is_three_minutes() {
        assert_eq!(SEARCH_TIMEOUT, Duration::from_secs(180));
        assert!(SEARCH_TIMEOUT_NOTE.contains("搜索超时"));
        assert!(SEARCH_TIMEOUT_NOTE.contains("部分结果"));
    }
}
