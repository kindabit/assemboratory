pub mod agent {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        #[sea_orm(indexed)]
        pub parent_id: Option<String>,
        pub name: String,

        /// 会话 id ，创建 agent 时分配
        pub session_id: String,

        pub provider_id: String,
        pub model_id: String,
        pub format: String,
        pub preset: String,

        pub network_parameter: Json,
        /// 网络异常时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub network_error_retry: i64,
        /// 服务端错误时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub server_error_retry: i64,
        /// 模型输出异常时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub malformed_output_retry: i64,

        /// 最近一次成功普通推理后的上下文大小估算，0 表示尚无统计。
        #[sea_orm(default_value = 0)]
        pub context_size: i64,
        /// 最近一次请求的平均生成速度，单位 tokens/秒。
        #[sea_orm(default_value = 0)]
        pub latest_tps: i32,
        /// 最近一次请求的缓存命中率，范围 0.0–1.0。
        #[sea_orm(default_value = 0)]
        pub latest_cache_hit_rate: f32,

        /// 缓存保活心跳间隔，0 表示不保活，单位为分钟。
        #[sea_orm(default_value = 0)]
        pub cache_heartbeat_interval: i64,
        /// 触发缓存保活心跳的最小上下文大小阈值。
        #[sea_orm(default_value = 0)]
        pub cache_heartbeat_minimal_context: i64,
        /// 最后一次普通推理请求的发起时间，Unix 毫秒；每次重试也会刷新。
        pub last_inference_request_time: Option<i64>,
        /// 最后一次缓存保活请求的发起时间，Unix 毫秒；失败也会记录。
        pub last_cache_heartbeat_time: Option<i64>,
        /// 缓存保活的绝对截止时间，Unix 毫秒。
        pub max_cache_heartbeat_time: Option<i64>,

        /// Agent 创建时确定的有序 ToolSpec 快照。
        pub initial_tools: Json,

        /// Agent 的工作目录绝对路径，创建时确定且不可修改；子 Agent 继承父 Agent。
        pub cwd: String,

        /// Agent 是否处于自动模式，默认为 false ，处于自动模式时所有工具调用无需审批，需要交互的工具自动返回交互失败，子智能体继承父智能体的设置
        #[sea_orm(default_value = false)]
        pub auto_mode: bool,

        /// 系统凭据名称，即真实 API Key 的 SHA-256 摘要。
        ///
        /// 同一 Key 的多个 Agent 共享一条系统凭据。
        #[sea_orm(indexed)]
        pub key_ref: String,
        #[sea_orm(default_value = false)]
        pub actor_running: bool,
        /// 归档 Agent 保留只读历史，不参与 Actor 恢复或任何写操作。
        #[sea_orm(default_value = false)]
        pub archived: bool,
        pub actor_state: String,
        pub error: Option<String>,
        pub created_at: i64,
        #[sea_orm(has_many)]
        pub agent_messages: HasMany<super::agent_message::Entity>,
        #[sea_orm(has_many)]
        pub agent_inbox: HasMany<super::agent_inbox::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod agent_preset {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent_preset")]
    pub struct Model {
        /// 用户输入的唯一名称，同时作为预设主键。
        #[sea_orm(primary_key, auto_increment = false)]
        pub name: String,
        /// 预设用途与适用场景的长文本说明，不会自动写入 Agent 历史。
        pub description: String,
        pub provider_id: String,
        pub model_id: String,
        pub format: String,
        pub preset: String,
        pub network_parameter: Json,
        /// 网络异常时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub network_error_retry: i64,
        /// 服务端错误时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub server_error_retry: i64,
        /// 模型输出异常时的重试次数， 0 表示不重试，负数表示无限重试
        #[sea_orm(default_value = 0)]
        pub malformed_output_retry: i64,
        /// 缓存保活心跳间隔，0 表示不保活，单位为分钟。
        #[sea_orm(default_value = 0)]
        pub cache_heartbeat_interval: i64,
        /// 触发缓存保活心跳的最小上下文大小阈值。
        #[sea_orm(default_value = 0)]
        pub cache_heartbeat_minimal_context: i64,
        /// 与 Agent 共用系统凭据；数据库中不保存真实 API Key。
        #[sea_orm(indexed)]
        pub key_ref: String,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod accepted_request {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "accepted_request")]
    pub struct Model {
        /// 全局唯一的请求 ID；插入成功即表示本次进程已受理该 ID。
        #[sea_orm(primary_key, auto_increment = false)]
        pub request_id: String,
        pub operation: String,
        pub created_at: i64,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod agent_message {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent_message")]
    pub struct Model {
        #[sea_orm(primary_key, unique_key = "message_id_agent")]
        pub id: i64,
        #[sea_orm(indexed, unique_key = "message_id_agent")]
        pub agent_id: String,
        pub message_type: String,
        pub text: Option<String>,
        #[sea_orm(indexed)]
        pub tool_call_id: Option<String>,
        pub tool_name: Option<String>,
        pub tool_arguments: Option<String>,
        // 每个表内最多一条消息引用同一次异步执行；跨表互斥由 Actor 的事务移动保证。
        #[sea_orm(unique)]
        pub async_tool_execution_id: Option<String>,
        pub created_at: i64,
        #[sea_orm(belongs_to, from = "agent_id", to = "id")]
        pub agent: BelongsTo<super::agent::Entity>,
        #[sea_orm(
            belongs_to,
            from = "(async_tool_execution_id, agent_id)",
            to = "(id, agent_id)"
        )]
        pub async_tool_execution: BelongsTo<Option<super::async_tool_execution::Entity>>,
        #[sea_orm(has_many)]
        pub media: HasMany<super::agent_message_media::Entity>,
        #[sea_orm(has_one)]
        pub tool_execution: HasOne<super::tool_execution::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod agent_inbox {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent_inbox")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(indexed)]
        pub agent_id: String,
        /// 该消息是否插队，只有 User 消息可能插队
        pub cut_in: bool,
        pub message_type: String,
        pub text: Option<String>,
        #[sea_orm(unique)]
        pub async_tool_execution_id: Option<String>,
        pub created_at: i64,
        #[sea_orm(belongs_to, from = "agent_id", to = "id")]
        pub agent: BelongsTo<super::agent::Entity>,
        #[sea_orm(
            belongs_to,
            from = "(async_tool_execution_id, agent_id)",
            to = "(id, agent_id)"
        )]
        pub async_tool_execution: BelongsTo<Option<super::async_tool_execution::Entity>>,
        #[sea_orm(has_many)]
        pub media: HasMany<super::agent_inbox_media::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod agent_message_media {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent_message_media")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        #[sea_orm(indexed, unique_key = "message_position")]
        pub message_id: i64,
        #[sea_orm(unique_key = "message_position")]
        pub position: i64,
        pub mime: String,
        pub blob: Vec<u8>,
        /// 用户上传媒体的小尺寸 WebP 预览；旧数据和工具产生的媒体可以没有预览。
        pub preview_blob: Option<Vec<u8>>,
        #[sea_orm(belongs_to, from = "message_id", to = "id")]
        pub message: BelongsTo<super::agent_message::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod agent_inbox_media {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "agent_inbox_media")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        #[sea_orm(indexed, unique_key = "inbox_position")]
        pub inbox_id: i64,
        #[sea_orm(unique_key = "inbox_position")]
        pub position: i64,
        pub mime: String,
        pub blob: Vec<u8>,
        /// 用户上传媒体的小尺寸 WebP 预览；旧数据和工具产生的媒体可以没有预览。
        pub preview_blob: Option<Vec<u8>>,
        #[sea_orm(belongs_to, from = "inbox_id", to = "id")]
        pub inbox: BelongsTo<super::agent_inbox::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod tool_execution {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "tool_execution")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            unique_key = "tool_execution_id_agent"
        )]
        pub id: String,
        #[sea_orm(unique)]
        pub message_id: i64,
        /// 与消息组成复合外键，保证执行记录不能跨 Agent 归属。
        #[sea_orm(indexed, unique_key = "tool_execution_id_agent")]
        pub agent_id: String,
        pub started_at: i64,
        #[sea_orm(belongs_to, from = "(message_id, agent_id)", to = "(id, agent_id)")]
        pub message: BelongsTo<super::agent_message::Entity>,
        #[sea_orm(has_one)]
        pub async_tool_execution: HasOne<super::async_tool_execution::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod async_tool_execution {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "async_tool_execution")]
    pub struct Model {
        #[sea_orm(
            primary_key,
            auto_increment = false,
            unique_key = "async_execution_id_agent"
        )]
        pub id: String,
        #[sea_orm(unique)]
        pub tool_execution_id: String,
        /// 与工具执行组成复合外键，并作为消息复合引用的父键。
        #[sea_orm(indexed, unique_key = "async_execution_id_agent")]
        pub agent_id: String,
        #[sea_orm(
            belongs_to,
            from = "(tool_execution_id, agent_id)",
            to = "(id, agent_id)"
        )]
        pub tool_execution: BelongsTo<super::tool_execution::Entity>,
        #[sea_orm(has_one)]
        pub agent_message: HasOne<super::agent_message::Entity>,
        #[sea_orm(has_one)]
        pub agent_inbox: HasOne<super::agent_inbox::Entity>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod usage_statistics {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "usage_statistics")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(indexed)]
        pub created_at: i64,
        #[sea_orm(indexed)]
        pub provider_id: String,
        pub model_id: String,
        pub prompt_tokens: Option<i64>,
        pub cache_hit_tokens: Option<i64>,
        pub cache_miss_tokens: Option<i64>,
        pub completion_tokens: Option<i64>,
        pub reasoning_tokens: Option<i64>,
        pub output_tokens: Option<i64>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}
