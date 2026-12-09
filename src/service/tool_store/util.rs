use std::{
    panic::AssertUnwindSafe,
    path::{Component, Path, PathBuf},
};

use futures_util::{FutureExt, future::BoxFuture};
use serde_json::Value;

use super::{
    InteractionError, PreflightError, tool_title,
    types::{Interaction, InteractionResult, RawToolResult, ToolExecResult},
};
use crate::System;

pub(crate) fn text_result(text: impl Into<String>) -> ToolExecResult {
    Some(Ok(RawToolResult {
        text: text.into(),
        media_list: Vec::new(),
    }))
}

pub(crate) fn text_error(text: impl Into<String>) -> ToolExecResult {
    Some(Err(text.into()))
}

pub(crate) async fn agent_cwd(system: &System, agent_id: &str) -> Result<PathBuf, String> {
    system
        .get_agent_cwd(agent_id)
        .await
        .map_err(|error| format!("获取 Agent 工作目录失败：{error}"))
}

/// 解析工具自行提取的路径，不假设工具参数的名称或 JSON 结构。
/// None 表示 Agent 工作目录本身；绝对路径不需要读取 Agent 配置。
pub(crate) async fn resolve_agent_path(
    system: &System,
    agent_id: &str,
    path: Option<&Path>,
) -> Result<PathBuf, String> {
    match path {
        Some(path) if path.is_absolute() => Ok(path.to_path_buf()),
        Some(path) => Ok(agent_cwd(system, agent_id).await?.join(path)),
        None => agent_cwd(system, agent_id).await,
    }
}

/// 判断解析后的工具路径是否位于 cwd 内。纯词法正规化同时支持尚不存在的新文件。
pub(crate) fn path_is_within_cwd(cwd: &Path, path: &Path) -> bool {
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    normalize_path(cwd)
        .is_some_and(|cwd| normalize_path(&resolved).is_some_and(|path| path.starts_with(cwd)))
}

/// 正规化绝对路径中的 `.` 与 `..`，不因目标尚不存在而失败。
fn normalize_path(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(
                    normalized.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    normalized.pop();
                }
                // 绝对路径不能通过 .. 跳出平台根目录。
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    Some(normalized)
}

fn panic_payload_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

/// 不需要交互的工具使用它
pub(crate) fn no_interaction(
    _system: System,
    _agent_id: String,
    _parameter: &Value,
) -> Result<Interaction, InteractionError> {
    Ok(Interaction::None)
}

/// 不需要预检的工具使用它
pub(crate) fn no_preflight(
    _system: System,
    _agent_id: String,
    _parameter: &Value,
    _interaction_result: InteractionResult,
) -> Result<Option<RawToolResult>, PreflightError> {
    Ok(None)
}

/// 审批交互被拒绝时返回被拒绝的结果，否则返回 None 由工具继续执行
///
/// 只接受审批交互的结果：没有发起审批的工具不会调用它，调用方负责从交互结果中取出审批结论
pub(crate) fn rejected_by_approval(
    tool_name: &str,
    parameter: &Value,
    is_approved: bool,
    reject_reason: String,
) -> Option<RawToolResult> {
    if is_approved {
        return None;
    }
    let title = tool_title(parameter).filter(|title| !title.trim().is_empty());
    Some(RawToolResult {
        text: crate::service::prompt::fill_tool_rejected(
            tool_name,
            title.as_deref(),
            &reject_reason,
        ),
        media_list: Vec::new(),
    })
}

pub(crate) fn catch_tool_panic(
    task: BoxFuture<'static, ToolExecResult>,
) -> BoxFuture<'static, ToolExecResult> {
    Box::pin(async move {
        match AssertUnwindSafe(task).catch_unwind().await {
            Ok(result) => result,
            Err(payload) => text_error(format!("发生 panic：{}", panic_payload_to_string(payload))),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cwd_approval_boundary_normalizes_paths_without_requiring_files_to_exist() {
        let cwd = if cfg!(windows) {
            Path::new(r"C:\work\agent")
        } else {
            Path::new("/work/agent")
        };
        for inside in [
            cwd.to_path_buf(),
            cwd.join("nested/new.txt"),
            cwd.join("nested/../new.txt"),
            cwd.join("./new.txt"),
        ] {
            assert!(path_is_within_cwd(cwd, &inside), "{}", inside.display());
        }
        for outside in [
            cwd.join("../outside.txt"),
            cwd.join("nested/../../outside.txt"),
            cwd.parent().unwrap().join("agent-other/file.txt"),
        ] {
            assert!(!path_is_within_cwd(cwd, &outside), "{}", outside.display());
        }
        assert!(path_is_within_cwd(cwd, Path::new("nested/new.txt")));
        assert!(!path_is_within_cwd(cwd, Path::new("../outside.txt")));
    }

    #[tokio::test]
    async fn absolute_paths_do_not_read_the_agent_cwd() {
        let system = System::new("sqlite::memory:").await.unwrap();
        let absolute = if cfg!(windows) {
            "C:\\absolute"
        } else {
            "/absolute"
        };
        let resolved = resolve_agent_path(&system, "missing-agent", Some(Path::new(absolute)))
            .await
            .unwrap();
        assert_eq!(resolved, Path::new(absolute));
    }

    #[tokio::test]
    async fn relative_and_default_paths_require_the_agent_cwd() {
        let system = System::new("sqlite::memory:").await.unwrap();
        for path in [Some(Path::new("relative.txt")), None] {
            let error = resolve_agent_path(&system, "missing-agent", path)
                .await
                .unwrap_err();
            assert!(error.contains("missing-agent"), "{error}");
        }
    }
}
