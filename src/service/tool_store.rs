mod read_local_text_file;

use futures_util::future::BoxFuture;
use serde_json::Value;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::types::AbstractMedia;

pub struct ToolDefinition {
    pub name: String,
    pub description: String,

    // 描述工具参数的 json schema
    pub parameters_schema: Value,
    pub exec: Exec,
}

pub struct RawToolResult {
    /// 工具产生的文本，既可能是正常结果，也可能是面向模型的错误说明
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

fn text_result(text: impl Into<String>) -> Option<RawToolResult> {
    Some(RawToolResult {
        text: text.into(),
        media_list: Vec::new(),
    })
}

/// 工具执行函数，返回 None 表示被取消
type Exec = fn(
    Value,
    CancellationToken,
) -> BoxFuture<'static, Option<RawToolResult>>;

pub struct ToolStore {
    definitions: Vec<ToolDefinition>,
}

impl ToolStore {
    pub fn definitions(&self) -> &[ToolDefinition] {
        &self.definitions
    }

    pub async fn execute(&self, name: &str, parameter: Value, cancel: CancellationToken) -> Result<Option<RawToolResult>, ToolStoreExecuteError> {
        let definition = self.definitions.iter().find(|def| def.name == name).ok_or(ToolStoreExecuteError::NoSuchTool { name: name.to_string() })?;
        Ok((definition.exec)(parameter, cancel).await)
    }
}

pub fn create_tool_store() -> ToolStore {
    ToolStore {
        definitions: vec![
            read_local_text_file::read_local_text_file()
        ]
    }
}

#[derive(Error, Debug)]
pub enum ToolStoreExecuteError {
    #[error("no such tool: {name}")]
    NoSuchTool { name: String },
}
