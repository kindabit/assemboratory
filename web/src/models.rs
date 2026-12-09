use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    OpenAIChatCompletions,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAIChatCompletions => "OpenAI Chat Completions",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    Off,
    Low,
    #[default]
    Medium,
    High,
    Max,
}

impl Preset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭推理",
            Self::Low => "低",
            Self::Medium => "中",
            Self::High => "高",
            Self::Max => "最高",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modality {
    Text,
    Image,
    Video,
    Audio,
}

impl Modality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "文本",
            Self::Image => "图片",
            Self::Video => "视频",
            Self::Audio => "音频",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub formats: Vec<Format>,
    pub presets: Vec<Preset>,
    pub input_modalities: Vec<Modality>,
    pub output_modalities: Vec<Modality>,
    /// 模型上下文窗口上限；0 表示元数据未提供。
    #[serde(default)]
    pub context_limit: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActorState {
    #[default]
    NoActor,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
}

impl ActorState {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoActor => "空闲",
            Self::Running => "运行中",
            Self::Pausing => "暂停中",
            Self::Paused => "已暂停",
            Self::Stopping => "停止中",
            Self::Stopped => "已停止",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkParameter {
    pub connection_timeout: u64,
    pub streaming_first_token_timeout: u64,
    pub streaming_sse_timeout: u64,
    pub non_streaming_response_timeout: u64,
}

impl Default for NetworkParameter {
    fn default() -> Self {
        Self {
            connection_timeout: 30_000,
            streaming_first_token_timeout: 180_000,
            streaming_sse_timeout: 30_000,
            non_streaming_response_timeout: 120_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters_schema: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub name: String,
    /// 创建时确定的工作目录；创建后不可修改。
    pub cwd: String,
    pub auto_mode: bool,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
    pub context_size: i64,
    #[serde(default)]
    pub latest_tps: i32,
    /// 最近一次成功请求的缓存命中率，范围 0.0–1.0。
    #[serde(default)]
    pub latest_cache_hit_rate: f32,
    pub cache_heartbeat_interval: i64,
    pub cache_heartbeat_minimal_context: i64,
    pub last_inference_request_time: Option<i64>,
    pub last_cache_heartbeat_time: Option<i64>,
    pub max_cache_heartbeat_time: Option<i64>,
    pub initial_tools: Vec<ToolSpec>,
    pub actor_running: bool,
    pub archived: bool,
    pub actor_state: ActorState,
    pub error: Option<String>,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

/// `current_path` 为 `None` 表示虚拟根：Windows 下列出盘符，其他平台从 `/` 开始。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryListing {
    pub current_path: Option<String>,
    /// 请求上一级时回传的值。Windows 盘符根没有实际父路径，但仍可通过
    /// `parent_path=None` 返回虚拟根；是否可向上只由 `can_go_up` 判断。
    pub parent_path: Option<String>,
    /// Windows 盘符根为 true，虚拟根本身为 false。
    pub can_go_up: bool,
    pub directories: Vec<DirectoryEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentPreset {
    pub name: String,
    pub description: String,
    pub provider_id: String,
    pub model_id: String,
    pub format: Format,
    pub preset: Preset,
    pub network_parameter: NetworkParameter,
    pub network_error_retry: i64,
    pub server_error_retry: i64,
    pub malformed_output_retry: i64,
    pub cache_heartbeat_interval: i64,
    pub cache_heartbeat_minimal_context: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageType {
    System,
    User,
    Cot,
    Output,
    ToolCall,
    ToolResult,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub position: i64,
    pub mime: String,
    pub size: u64,
    pub has_preview: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttachmentPreview {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub url: String,
    /// 待发送文件使用临时 Blob URL；历史媒体使用普通 GET URL。
    pub revoke_on_close: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub agent_id: String,
    /// 历史消息没有该字段；只有 inbox 中的消息使用它。
    #[serde(default)]
    pub cut_in: bool,
    pub message_type: MessageType,
    pub text: Option<String>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_arguments: Option<String>,
    #[serde(default)]
    pub async_tool_execution_id: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub medias: Vec<Media>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AsyncToolCallInfo {
    pub async_tool_execution_id: String,
    pub tool_execution_id: String,
    pub agent_id: String,
    pub call_message_id: i64,
    pub tool_name: String,
    pub tool_parameter: String,
}

/// 与后端 serde 的默认 externally-tagged 表示保持一致。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interaction {
    Approval { message: String },
    Question { questions: Vec<Question> },
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub brief: String,
    pub detail: Option<String>,
    pub options: Vec<QuestionOption>,
    pub multiple: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub brief: String,
    pub detail: Option<String>,
}

/// 与后端 serde 的默认 externally-tagged 表示保持一致。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InteractionResult {
    Approval {
        is_approved: bool,
        reject_reason: String,
    },
    Question {
        answers: Vec<QuestionAnswer>,
    },
    None,
}

/// 与 `questions` 按下标一一对应。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub selected_options: Vec<usize>,
    pub free_answer: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingInteraction {
    pub interaction_id: i64,
    pub interaction: Interaction,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentSnapshot {
    pub message: Vec<Message>,
    pub inbox: Vec<Message>,
    #[serde(rename = "asyncToolCalls", default)]
    pub async_tool_calls: Vec<AsyncToolCallInfo>,
    #[serde(default)]
    pub interactions: Vec<PendingInteraction>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelUsage {
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub cache_hit_tokens: Option<i32>,
    pub cache_miss_tokens: Option<i32>,
    #[serde(default)]
    pub reasoning_tokens: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsageStatisticsQuery {
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsageStatisticsRecord {
    pub id: i64,
    pub created_at: i64,
    pub provider_id: String,
    pub model_id: String,
    pub prompt_tokens: Option<i64>,
    pub cache_hit_tokens: Option<i64>,
    pub cache_miss_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageStatisticsSummary {
    pub request_count: i64,
    pub prompt_tokens: i64,
    pub cache_hit_tokens: i64,
    pub cache_miss_tokens: i64,
    pub completion_tokens: i64,
    pub reasoning_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UsageStatisticsPage {
    pub rows: Vec<UsageStatisticsRecord>,
    pub summary: UsageStatisticsSummary,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FinishReason {
    Stop,
    Length,
    ContentFilter,
    ToolCalls,
    InsufficientSystemResource,
    Aborted,
    Sensitive,
    ModelContextWindowExceeded,
    NetworkError,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CotDelta {
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OutputDelta {
    pub text: String,
}

/// 与后端 serde 的默认 externally-tagged 表示保持一致。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ModelDelta {
    Cot(CotDelta),
    Output(OutputDelta),
    ToolCallId { index: i64, text: String },
    ToolCallName { index: i64, text: String },
    ToolCallArguments { index: i64, text: String },
    Usage(ModelUsage),
    Finish(FinishReason),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum AgentEvent {
    NewInbox { inbox: Message },
    InboxRemoved { inbox_id: i64 },
    MessageAppended { message: Message },
    InferenceStarted,
    ModelDelta { delta: ModelDelta },
    InferenceFinished { is_error: bool },
    AsyncToolExecStarted { async_tool_info: AsyncToolCallInfo },
    AsyncToolExecFinished { async_tool_execution_id: String },
    FinalOutput,
    NewInteraction { interaction: PendingInteraction },
    InteractionResolved { interaction_id: i64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ServerEvent {
    AgentCreate { agent: Agent },
    AgentUpdate { agent: Agent },
    AgentDelete { agent_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentCommand {
    Pause,
    Stop,
    Resume,
}

impl AgentCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Stop => "Stop",
            Self::Resume => "Resume",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionStatus {
    #[default]
    Connecting,
    Connected,
    Reconnecting,
    Offline,
}

impl ConnectionStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => "连接中",
            Self::Connected => "已连接",
            Self::Reconnecting => "正在重连",
            Self::Offline => "已断开",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_event_matches_backend_externally_tagged_json() {
        let event: AgentEvent = serde_json::from_value(json!("FinalOutput")).unwrap();
        assert!(matches!(event, AgentEvent::FinalOutput));

        let event: AgentEvent = serde_json::from_value(json!({
            "ModelDelta": { "delta": { "Output": { "text": "hello" } } }
        }))
        .unwrap();
        let AgentEvent::ModelDelta {
            delta: ModelDelta::Output(output),
        } = event
        else {
            panic!("unexpected event");
        };
        assert_eq!(output.text, "hello");

        let event: AgentEvent = serde_json::from_value(json!({
            "ModelDelta": { "delta": { "Finish": "Stop" } }
        }))
        .unwrap();
        assert!(matches!(
            event,
            AgentEvent::ModelDelta {
                delta: ModelDelta::Finish(FinishReason::Stop)
            }
        ));

        let event: AgentEvent = serde_json::from_value(json!({
            "NewInbox": {
                "inbox": {
                    "id": 1,
                    "agent_id": "agent",
                    "cut_in": true,
                    "message_type": "User",
                    "text": "queued",
                    "created_at": 0
                }
            }
        }))
        .unwrap();
        assert!(matches!(
            event,
            AgentEvent::NewInbox { inbox } if inbox.cut_in
        ));
    }

    #[test]
    fn interaction_events_match_backend_externally_tagged_json() {
        let event: AgentEvent = serde_json::from_value(json!({
            "NewInteraction": {
                "interaction": {
                    "interaction_id": 7,
                    "interaction": { "Approval": { "message": "run shell" } }
                }
            }
        }))
        .unwrap();
        let AgentEvent::NewInteraction { interaction } = event else {
            panic!("unexpected event");
        };
        assert_eq!(interaction.interaction_id, 7);
        assert_eq!(
            interaction.interaction,
            Interaction::Approval {
                message: "run shell".to_owned()
            }
        );

        let event: AgentEvent =
            serde_json::from_value(json!({ "InteractionResolved": { "interaction_id": 7 } }))
                .unwrap();
        assert!(matches!(
            event,
            AgentEvent::InteractionResolved { interaction_id } if interaction_id == 7
        ));

        let result: InteractionResult = serde_json::from_value(json!({
            "Approval": { "is_approved": false, "reject_reason": "too risky" }
        }))
        .unwrap();
        assert_eq!(
            result,
            InteractionResult::Approval {
                is_approved: false,
                reject_reason: "too risky".to_owned()
            }
        );
        assert_eq!(
            serde_json::to_value(InteractionResult::None).unwrap(),
            json!("None")
        );
    }

    #[test]
    fn question_interactions_match_backend_externally_tagged_json() {
        let event: AgentEvent = serde_json::from_value(json!({
            "NewInteraction": {
                "interaction": {
                    "interaction_id": 8,
                    "interaction": {
                        "Question": {
                            "questions": [
                                {
                                    "brief": "使用哪个语言？",
                                    "detail": "后端服务",
                                    "options": [
                                        { "brief": "Rust（推荐）", "detail": "现有技术栈" },
                                        { "brief": "Go", "detail": null }
                                    ],
                                    "multiple": false
                                },
                                { "brief": "还有什么补充？", "detail": null, "options": [], "multiple": null }
                            ]
                        }
                    }
                }
            }
        }))
        .unwrap();
        let AgentEvent::NewInteraction { interaction } = event else {
            panic!("unexpected event");
        };
        assert_eq!(interaction.interaction_id, 8);
        let Interaction::Question { questions } = interaction.interaction else {
            panic!("unexpected interaction");
        };
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].brief, "使用哪个语言？");
        assert_eq!(questions[0].detail.as_deref(), Some("后端服务"));
        assert_eq!(questions[0].options.len(), 2);
        assert_eq!(questions[0].options[0].brief, "Rust（推荐）");
        assert_eq!(
            questions[0].options[0].detail.as_deref(),
            Some("现有技术栈")
        );
        assert_eq!(questions[0].options[1].detail, None);
        assert_eq!(questions[0].multiple, Some(false));
        assert!(questions[1].options.is_empty());
        assert_eq!(questions[1].multiple, None);

        let result = InteractionResult::Question {
            answers: vec![QuestionAnswer {
                selected_options: vec![1],
                free_answer: "用 Go".to_owned(),
            }],
        };
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            json!({
                "Question": {
                    "answers": [{ "selected_options": [1], "free_answer": "用 Go" }]
                }
            })
        );
        assert_eq!(
            serde_json::from_value::<InteractionResult>(json!({
                "Question": { "answers": [{ "selected_options": [], "free_answer": "" }] }
            }))
            .unwrap(),
            InteractionResult::Question {
                answers: vec![QuestionAnswer::default()]
            }
        );
    }

    #[test]
    fn provider_model_reads_context_limit() {
        let providers: Vec<Provider> = serde_json::from_value(json!([{
            "id": "provider-1",
            "name": "Provider",
            "models": [{
                "id": "model-1",
                "name": "Model",
                "formats": ["OpenAIChatCompletions"],
                "presets": ["Medium"],
                "input_modalities": ["Text"],
                "output_modalities": ["Text"],
                "context_limit": 1048576
            }]
        }]))
        .unwrap();
        assert_eq!(providers[0].models[0].context_limit, 1_048_576);
    }

    #[test]
    fn directory_listing_matches_virtual_and_drive_roots() {
        let virtual_root: DirectoryListing = serde_json::from_value(json!({
            "current_path": null,
            "parent_path": null,
            "can_go_up": false,
            "directories": [{ "name": "C:\\", "path": "C:\\" }]
        }))
        .unwrap();
        assert_eq!(virtual_root.current_path, None);
        assert!(!virtual_root.can_go_up);
        assert_eq!(virtual_root.directories[0].name, "C:\\");

        let drive_root: DirectoryListing = serde_json::from_value(json!({
            "current_path": "C:\\",
            "parent_path": null,
            "can_go_up": true,
            "directories": []
        }))
        .unwrap();
        assert_eq!(drive_root.current_path.as_deref(), Some("C:\\"));
        assert_eq!(drive_root.parent_path, None);
        assert!(drive_root.can_go_up);
        assert!(drive_root.directories.is_empty());
    }

    #[test]
    fn server_event_matches_backend_json() {
        let event: ServerEvent = serde_json::from_value(json!({
            "AgentDelete": { "agent_id": "agent-1" }
        }))
        .unwrap();
        assert!(matches!(event, ServerEvent::AgentDelete { agent_id } if agent_id == "agent-1"));
    }
}
