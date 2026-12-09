use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use std::{path::Path, sync::Arc};

use crate::{
    System,
    service::{
        provider_store::types::Modality,
        tool_store::{
            RawToolResult, ToolDefinition, ToolExecOutcome, ToolExecResult, no_interaction,
            no_preflight, resolve_agent_path, text_error,
        },
    },
    system::message_agent::{MAX_OTHER_MEDIA_SIZE, MAX_VIDEO_MEDIA_SIZE},
    types::AbstractMedia,
};

pub fn read_media() -> ToolDefinition {
    ToolDefinition {
        name: "read_media".to_owned(),
        description: crate::service::prompt::render_template(
            "tool_store/built_in/read_media.md",
            include_str!("./read_media.md"),
            minijinja::context! {
                max_video_media_size => format_media_size(MAX_VIDEO_MEDIA_SIZE),
                max_other_media_size => format_media_size(MAX_OTHER_MEDIA_SIZE),
            },
        ),
        parameters_schema: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "minLength": 1,
                    "description": "要读取的本地媒体文件的相对路径或绝对路径"
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
        exec: Arc::new(exec),
        interact: no_interaction,
        approval_path: None,
        preflight: no_preflight,
    }
}

/// 将字节数写成文案里的大小，整 MB 时按 1024 进制缩写，否则保留字节数。
fn format_media_size(size: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if size % MB == 0 {
        format!("{}MB", size / MB)
    } else {
        format!("{size} 字节")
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

async fn exec_async_with_agent(
    system: System,
    agent_id: String,
    parameters: Value,
    cancel: CancellationToken,
) -> ToolExecResult {
    if cancel.is_cancelled() {
        return None;
    }
    let Some(parameters) = parameters.as_object() else {
        return text_error("参数非法，工具参数必须是 JSON 对象");
    };
    if let Some(name) = parameters
        .keys()
        .find(|name| !matches!(name.as_str(), "path"))
    {
        return text_error(format!("参数 {name} 非法，不支持该参数"));
    }
    let path = match parameters.get("path") {
        Some(Value::String(path)) if !path.is_empty() => path,
        _ => return text_error("参数 path 非法，path 必须是非空字符串"),
    };

    // 媒体类型只由扩展名决定，扩展名无法识别或不是媒体文件时直接拒绝。
    let Some(mime) = mime_guess::from_path(path).first() else {
        return text_error(format!(
            "无法识别文件{path}的媒体类型，read_media 只能读取扩展名可识别的图片、视频或音频文件"
        ));
    };
    let Some(modality) = Modality::from_media_mime(mime.as_ref()) else {
        return text_error(format!(
            "文件{path}不是媒体文件（MIME：{mime}），read_media 只能读取图片、视频或音频文件"
        ));
    };
    let limit = if modality == Modality::Video {
        MAX_VIDEO_MEDIA_SIZE
    } else {
        MAX_OTHER_MEDIA_SIZE
    };

    let resolved_path = match resolve_agent_path(&system, &agent_id, Some(Path::new(path))).await {
        Ok(path) => path,
        Err(error) => return text_error(error),
    };

    // 先校验大小再读取内容，避免把超出上限的文件整个读进内存。
    let metadata = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::metadata(&resolved_path) => {
            match result {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return text_error(format!("文件{path}不存在"));
                }
                Err(error) => return text_error(format!("读取文件{path}的元数据失败：{error}")),
            }
        }
    };
    if !metadata.is_file() {
        return text_error(format!("路径{path}不是文件"));
    }
    if metadata.len() > limit {
        return text_error(format!(
            "文件{path}的大小为{}，超过了{}的上限",
            format_media_size(metadata.len()),
            format_media_size(limit)
        ));
    }

    let blob = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = tokio::fs::read(&resolved_path) => {
            match result {
                Ok(blob) => blob,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return text_error(format!("文件{path}不存在"));
                }
                Err(error) => return text_error(format!("读取文件{path}失败：{error}")),
            }
        }
    };
    if blob.is_empty() {
        return text_error(format!("文件{path}为空"));
    }

    Some(Ok(RawToolResult {
        text: format!("文件：{path}\nMIME：{mime}\n大小：{} 字节", blob.len()),
        media_list: vec![AbstractMedia {
            mime: mime.to_string(),
            blob,
        }],
    }))
}

#[cfg(test)]
async fn exec_async(parameters: Value, cancel: CancellationToken) -> ToolExecResult {
    let system = System::new("sqlite::memory:").await.unwrap();
    exec_async_with_agent(system, "test-agent".to_owned(), parameters, cancel).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path_of(path: &Path) -> Value {
        json!({ "path": path.to_string_lossy() })
    }

    async fn execute(parameters: Value) -> Result<RawToolResult, String> {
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
    fn description_states_the_shared_size_limits() {
        let definition = read_media();
        assert!(!definition.description.contains("{{"));
        assert!(
            definition
                .description
                .contains(&format_media_size(MAX_VIDEO_MEDIA_SIZE))
        );
        assert!(
            definition
                .description
                .contains(&format_media_size(MAX_OTHER_MEDIA_SIZE))
        );
    }

    #[test]
    fn formats_whole_megabytes_and_falls_back_to_bytes() {
        assert_eq!(format_media_size(MAX_VIDEO_MEDIA_SIZE), "100MB");
        assert_eq!(format_media_size(MAX_OTHER_MEDIA_SIZE), "10MB");
        assert_eq!(format_media_size(1024 * 1024 + 1), "1048577 字节");
    }

    #[tokio::test]
    async fn attaches_the_media_file_and_reports_its_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.png");
        tokio::fs::write(&path, b"\x89PNG\r\n\x1a\n").await.unwrap();

        let result = execute(path_of(&path)).await.unwrap();
        assert_eq!(
            result.text,
            format!(
                "文件：{}\nMIME：image/png\n大小：8 字节",
                path.to_string_lossy()
            )
        );
        assert_eq!(result.media_list.len(), 1);
        assert_eq!(result.media_list[0].mime, "image/png");
        assert_eq!(result.media_list[0].blob, b"\x89PNG\r\n\x1a\n");
    }

    #[tokio::test]
    async fn rejects_invalid_parameters() {
        assert_eq!(
            execute_error(json!(null)).await,
            "参数非法，工具参数必须是 JSON 对象"
        );
        assert_eq!(
            execute_error(json!({ "path": "sample.png", "start": 1 })).await,
            "参数 start 非法，不支持该参数"
        );
        assert_eq!(
            execute_error(json!({ "path": "" })).await,
            "参数 path 非法，path 必须是非空字符串"
        );
        assert_eq!(
            execute_error(json!({})).await,
            "参数 path 非法，path 必须是非空字符串"
        );
    }

    #[tokio::test]
    async fn rejects_files_that_are_not_media() {
        let directory = tempfile::tempdir().unwrap();

        let text = directory.path().join("sample.txt");
        tokio::fs::write(&text, b"text").await.unwrap();
        let error = execute_error(path_of(&text)).await;
        assert!(error.contains("不是媒体文件"), "{error}");
        assert!(error.contains("text/plain"), "{error}");

        let unknown = directory.path().join("sample.unknown-extension");
        tokio::fs::write(&unknown, b"data").await.unwrap();
        let error = execute_error(path_of(&unknown)).await;
        assert!(error.contains("无法识别"), "{error}");
    }

    #[tokio::test]
    async fn rejects_missing_empty_and_oversized_files() {
        let directory = tempfile::tempdir().unwrap();

        let missing = directory.path().join("missing.png");
        assert_eq!(
            execute_error(path_of(&missing)).await,
            format!("文件{}不存在", missing.to_string_lossy())
        );

        let empty = directory.path().join("empty.png");
        tokio::fs::write(&empty, b"").await.unwrap();
        assert_eq!(
            execute_error(path_of(&empty)).await,
            format!("文件{}为空", empty.to_string_lossy())
        );

        let oversized = directory.path().join("oversized.png");
        // 只设置长度而不写入内容，测试不需要真的分配超过上限的磁盘空间。
        std::fs::File::create(&oversized)
            .unwrap()
            .set_len(MAX_OTHER_MEDIA_SIZE + 1)
            .unwrap();
        let error = execute_error(path_of(&oversized)).await;
        assert!(error.contains("超过了10MB的上限"), "{error}");
    }

    #[tokio::test]
    async fn cancellation_wins_over_reading() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.png");
        tokio::fs::write(&path, b"\x89PNG\r\n\x1a\n").await.unwrap();

        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(exec_async(path_of(&path), cancel).await.is_none());
    }
}
