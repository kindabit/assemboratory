use std::{path::Path, sync::Arc};

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{InteractionError, PreflightError};
use crate::{System, types::AbstractMedia};

/// 准备一次工具交互，返回 [`Interaction::None`] 表示该工具在当前参数下不需要交互
/// 工具不存在或参数非法时返回 [`InteractionError`]，此时不会发起任何交互
/// fn(system, agent_id, parameter)
pub type Interact = fn(System, String, &Value) -> Result<Interaction, InteractionError>;

/// 从审批工具参数中提取需要与 Agent cwd 比较的路径；Shell 等工具不声明此字段。
pub type ApprovalPath = for<'a> fn(&'a Value) -> Option<&'a Path>;

/// 工具执行前的预检，返回 [`Ok(Some)`] 表示工具不需要再执行，Agent Actor 直接把结果作为 ToolResult
/// 工具不存在、参数非法、交互结果的变体与交互不匹配或工具自己拒绝交互结果时返回 [`PreflightError`]
/// fn(system, agent_id, parameter, interaction result)
pub type Preflight =
    fn(System, String, &Value, InteractionResult) -> Result<Option<RawToolResult>, PreflightError>;

/// 准备一次工具执行。真正的同步或异步工作由返回的 Future 完成。
/// 使用 Arc 闭包让动态工具可以捕获自己的客户端和远端工具名。
pub type Exec = Arc<
    dyn Fn(System, String, Value, CancellationToken) -> ToolExecOutcome + Send + Sync + 'static,
>;

/// 一次推理请求所需的工具元数据，不包含任何执行行为或客户端。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters_schema: Value,
}

pub struct ToolDefinition {
    pub name: String,

    pub description: String,

    // 描述工具参数的 json schema
    pub parameters_schema: Value,

    pub interact: Interact,

    /// 各工具根据自己的参数结构提取审批路径；正规化后位于 cwd 内时跳过审批。
    pub approval_path: Option<ApprovalPath>,

    pub preflight: Preflight,

    pub exec: Exec,
}

impl ToolDefinition {
    pub fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.clone(),
            description: self.description.clone(),
            parameters_schema: self.parameters_schema.clone(),
        }
    }
}

pub struct RawToolResult {
    /// 工具成功产生的文本正文
    pub text: String,
    pub media_list: Vec<AbstractMedia>,
}

pub type ToolExecResult = Option<Result<RawToolResult, String>>;

pub enum ToolExecOutcome {
    Sync(BoxFuture<'static, ToolExecResult>),
    Async {
        /// 异步工具调用必填的标题，由 ToolStore 在解析参数后统一填入。
        title: String,
        /// 立即回填给大模型的回执
        receipt: RawToolResult,
        /// tokio 任务句柄，返回 None 表示被取消，返回 Some(Err) 表示执行失败
        task: BoxFuture<'static, ToolExecResult>,
    },
}

/// 一个需要用户回答的问题
#[derive(Clone, Serialize)]
pub struct Question {
    /// 问题简述，单行
    pub brief: String,
    /// 问题详情
    pub detail: Option<String>,
    /// 候选选项，可以为空
    pub options: Vec<QuestionOption>,
    /// 是否允许选中多个候选项；没有候选项时可以省略
    pub multiple: Option<bool>,
}

/// 问题的一个候选选项
#[derive(Clone, Serialize)]
pub struct QuestionOption {
    /// 候选简述，单行
    pub brief: String,
    /// 候选详情
    pub detail: Option<String>,
}

/// 用户对一个问题的回答，与 [`Question`] 按下标一一对应
#[derive(Debug, Deserialize)]
pub struct QuestionAnswer {
    /// 被选中的候选项在对应问题 options 中的下标
    pub selected_options: Vec<usize>,
    /// 用户的自由回答内容
    pub free_answer: String,
}

/// 一个交互，一个需要客户端参与的过程
#[derive(Clone, Serialize)]
pub enum Interaction {
    /// 审批交互
    Approval {
        /// 呈现给用户的需要被审批的内容，由工具决定如何生成
        message: String,
    },

    /// 提问交互
    Question {
        /// 呈现给用户的问题清单，由工具决定如何生成
        questions: Vec<Question>,
    },

    /// 表示不需要交互
    None,
}

impl Interaction {
    /// 交互结果必须与交互本身的变体一一对应，否则结算会绕过工具自己声明的交互
    ///
    /// 结果的内容是否与交互声明的内容一致由工具自己在预检中判断
    pub(super) fn accepts(&self, interaction_result: &InteractionResult) -> bool {
        matches!(
            (self, interaction_result),
            (
                Interaction::Approval { .. },
                InteractionResult::Approval { .. }
            ) | (
                Interaction::Question { .. },
                InteractionResult::Question { .. }
            ) | (Interaction::None, InteractionResult::None)
        )
    }
}

/// 交互结果，与 [`Interaction`] 中的变体一一对应
#[derive(Deserialize)]
pub enum InteractionResult {
    /// 审批交互结果
    Approval {
        is_approved: bool,
        reject_reason: String,
    },

    /// 提问交互结果，与 [`Interaction::Question`] 中的问题按下标一一对应
    Question { answers: Vec<QuestionAnswer> },

    /// 表示不需要交互
    None,
}

/// 一条等待结算的交互，客户端凭 interaction_id 结算
#[derive(Clone, Serialize)]
pub struct PendingInteraction {
    pub interaction_id: i64,
    pub interaction: Interaction,
}

/// 一条等待结算的交互以及把结算结果送回等待方的通道
pub(super) struct WaitingInteraction {
    pub(super) interaction: Interaction,
    pub(super) responder: oneshot::Sender<InteractionResult>,
}
