//! 简写说明：
//! - System = 类型为 System 的消息
//! - User = 类型为 User 的消息
//! - Cot = 类型为 Cot 的消息
//! - Output = 类型为 Output 的消息
//! - ToolCall = 类型为 ToolCall 的消息
//! - ToolResult = 类型为 ToolResult 的消息
//! - inbox = agent_inbox 表
//! - message = agent_message 表
//! - tool_execution = tool_execution 表
//! - async_tool_execution = async_tool_execution 表
//! - InboxRemoved = AgentEvent::InboxRemoved 枚举变体
//! - MessageAppended = AgentEvent::MessageAppended 枚举变体
//! - InferenceStarted = AgentEvent::InferenceStarted 枚举变体
//! - ModelDelta = AgentEvent::ModelDelta 枚举变体
//! - InferenceFinished = AgentEvent::InferenceFinished 枚举变体
//! - FinalOutput = AgentEvent::FinalOutput 枚举变体
//! - delta = 一个 ModelResponseDelta
//!
//! Actor 的基本结构是一个循环，该循环用伪代码表示如下：
//!
//! ```text
//! match actor_state {
//!     Running => {
//!         检查命令队列（接住上一次退出时可能漏掉的命令）
//!         match 最新命令 {
//!             Stop => {
//!                 将 actor_state 从 Running 切换为 Stopped
//!                 进入下一个循环
//!             }
//!             Pause => {
//!                 将 actor_state 从 Running 切换为 Paused
//!                 进入下一个循环
//!             }
//!             Resume => 其它命令无需特殊操作，继续执行
//!         }
//!     }
//!     Pausing => {
//!         （服务器在执行 Pause 命令时崩溃）
//!         将 actor_state 从 Pausing 切换至 Paused 然后重新开始循环
//!     }
//!     Paused => {
//!         等待新命令
//!         match 新命令 {
//!             Stop => 将 actor_state 从 Paused 切换至 Stopped 然后重新开始循环
//!             Resume => 将 actor_state 从 Paused 切换至 Running 然后继续执行
//!             Pause => 忽视该命令，重新开始循环
//!         }
//!     }
//!     Stopping => {
//!         服务器在执行 Stop 命令时崩溃
//!         将 actor_state 从 Stopping 切换至 Stopped 然后重新开始循环
//!     }
//!     Stopped => {
//!         等待新命令
//!         match 新命令 {
//!             Stop => 忽视该命令，重新开始循环
//!             Resume => 将 actor_state 从 Stopped 切换至 Running 然后继续执行
//!             Pause => 将 actor_state 从 Stopped 切换至 Paused 然后重新开始循环
//!         }
//!     }
//!     NoActor => 不可能情况，直接退出 Actor
//! }
//! let last_message = agent_message 表中忽略 System 后属于该 Agent 的最后一条消息
//! if last_message is None {
//!     if agent_inbox 中有属于该 Agent 的 User 消息 {
//!         将所有属于该 Agent 的 User 消息和 System 消息从 inbox 搬运至 message ， System 在前， User 在后， System 和 System 之间保留原有相对位置， User 和 User 之间保留原有相对位置
//!         在一个事务内搬运所有消息，搬运完成后对每条消息发布一个 InboxRemoved 和 MessageAppended 事件，然后进入下一个循环
//!     }
//!     else {
//!         执行最终 inbox 检查并退出 Actor ，如果执行最终 inbox 检查时发现有 User 则转而进入下一个循环
//!     }
//! }
//! let last_message_type = last_message 的消息类型
//! match last_message_type {
//!     System => 不可能情况，直接退出 Actor
//!     User => {
//!         检查一次命令队列（尽可能避免在推理过程中执行 Stop 命令）
//!         match 最新命令 {
//!             Stop => {
//!                 将 actor_state 从 Running 切换为 Stopped
//!                 进入下一个循环
//!             }
//!             Pause => {
//!                 将 actor_state 从 Running 切换为 Paused
//!                 进入下一个循环
//!             }
//!             Resume => 其它命令无需特殊操作，继续执行
//!         }
//!
//!         if inbox 中有属于该 Agent 的 User 消息 {
//!             按 last_message is None 中的逻辑执行搬运
//!         }
//!
//!         收集完整的消息历史
//!         发布 InferenceStarted 事件
//!         执行一次推理请求，积累 delta ，对每个 delta 发布一个 ModelDelta 事件直到模型输出收集完毕
//!         检查模型输出，只接受 [0, 1] 个 Cot + 1 个 Output 或者 [0, 1] 个 Cot + [0, 1] 个 Output + [1, 正无穷] 个 ToolCall 这两种组合
//!         同一批 ToolCall 的 index 和 tool_call_id 必须非空且无重复，其它组合均视为异常输出（也就是说不可能出现 Cot 结尾的情况）
//!         将模型输出按 Cot -> Output -> ToolCall 的顺序加入 message ，其中 ToolCall 按照 index 顺序进入 message
//!         在一个事务内持久化所有模型输出，持久化完成后对每一条模型消息发布一个 MessageAppended 事件，最后发布 InferenceFinished 事件并进入下一个循环
//!
//!         if 在收集模型输出的过程中收到 Pause 命令 {
//!             将 actor_state 从 Running 切换为 Pausing
//!             正常积累模型输出、校验、发布事件和持久化
//!             if 在积累过程中收到 Resume 命令 {
//!                 将 actor_state 从 Pausing 切换为 Running ，然后按原定方式继续执行
//!             }
//!             else if 在积累过程中收到 Stop 命令 {
//!                 将 actor_state 从 Pausing 切换为 Stopping
//!                 中断推理请求并发布 InferenceFinished
//!                 将 actor_state 从 Stopping 切换为 Stopped
//!             }
//!             else if 在积累过程中收到 Pause 命令或没有收到新的命令 {
//!                 在进入下一个循环前，将 actor_state 从 Pausing 切换为 Paused
//!             }
//!             进入下一个循环
//!         }
//!         if 在收集模型输出的过程中收到 Stop 命令 {
//!             将 actor_state 从 Running 切换为 Stopping
//!             中断推理请求并发布 InferenceFinished
//!             将 actor_state 从 Stopping 切换为 Stopped
//!             进入下一个循环
//!         }
//!         注：这两个 if 分支只是写在后面，不代表在后面执行
//!     }
//!     ToolCall => {
//!         获取 message 中属于该 Agent 的尾部的所有 ToolCall ，取 index 最小者
//!         if 该 ToolCall 在 tool_execution 中已有执行记录 {
//!             回填一条带统一失败元数据的“工具执行异常，结果未知，副作用未知” ToolResult 进入 message
//!             发布 MessageAppended 事件并进入下一个循环
//!         }
//!         else {
//!             检查一次命令队列（尽可能避免在工具执行途中执行 Stop 命令）
//!             match 最新命令 {
//!                 Stop => {
//!                     将 actor_state 从 Running 切换为 Stopped
//!                     进入下一个循环
//!                 }
//!                 Pause => {
//!                     将 actor_state 从 Running 切换为 Paused
//!                     进入下一个循环
//!                 }
//!                 Resume => 其它命令无需特殊操作，继续执行
//!             }
//!
//!             解析 ToolCall 的参数，参数只解析一次，交互、预检和执行共用同一份解析结果
//!             if 参数不是合法 JSON {
//!                 回填一条参数非法的错误 ToolResult 进入 message
//!                 发布 MessageAppended 事件并进入下一个循环
//!             }
//!
//!             执行交互，获取交互结果（ Actor 不关心工具是否需要交互，也不关心交互结果的内容， Actor 只作为中间人将交互结果带给工具的预检）
//!             （注：等待交互期间不处理命令，交互结算后才会继续；等待交互期间交互被撤回则执行异常失败流程）
//!             if 交互阶段发现工具不存在、参数非法等错误 {
//!                 回填一条工具错误的 ToolResult 进入 message，注意 ToolResult 需要保持和 ToolCall 相同的 tool_call_id
//!                 （注：此时工具不会被执行，也不会在 tool_execution 中创建执行记录）
//!                 发布 MessageAppended 事件并进入下一个循环
//!             }
//!
//!             执行预检，将参数和交互结果一并带入
//!             if 预检发现工具不存在、参数非法、交互结果的变体与交互不匹配或工具自己拒绝交互结果 {
//!                 回填一条工具错误的 ToolResult 进入 message，注意 ToolResult 需要保持和 ToolCall 相同的 tool_call_id
//!                 （注：此时工具不会被执行，也不会在 tool_execution 中创建执行记录）
//!                 发布 MessageAppended 事件并进入下一个循环
//!             }
//!             if 预检返回结果 {
//!                 将该结果作为 ToolResult 插入 message 中，注意 ToolResult 需要保持和 ToolCall 相同的 tool_call_id
//!                 （注：此时工具不会被执行，也不会在 tool_execution 中创建执行记录）
//!                 发布 MessageAppended 事件并进入下一个循环
//!             }
//!
//!             在 tool_execution 中创建执行记录
//!             执行工具
//!             match 工具结果 {
//!                 ToolExecOutcome::Sync （同步工具调用） => {
//!                     将 ToolResult 插入 message 中，注意 ToolResult 需要保持和 ToolCall 相同的 tool_call_id
//!                     发布 MessageAppended 事件并进入下一个循环
//!                 }
//!                 ToolExecOutcome::Async （异步工具调用） => {
//!                     在 async_tool_execution 中创建一条指向该 tool_execution 的记录，表示异步工具的执行已经开始
//!                     在同一个事务中将 ToolResult （回执）插入 message 中，注意 ToolResult 需要保持和 ToolCall 相同的 tool_call_id
//!                     （注：在 async_tool_execution 中尚未出现记录时，异步工具与同步工具无异）
//!                     把句柄交给 async tool supervisor 去执行异步工具
//!                     发布 MessageAppended 事件并进入下一个循环
//!                 }
//!             }
//!
//!             if 在等待工具返回的过程中收到 Pause 命令 {
//!                 将 actor_state 从 Running 切换为 Pausing
//!                 等待工具执行完成后，持久化 ToolResult 并发布 MessageAppended
//!                 if 在等待过程中收到 Resume 命令 {
//!                     将 actor_state 从 Pausing 切换为 Running ，然后按原定方式继续执行
//!                 }
//!                 else if 在等待过程中收到 Stop 命令 {
//!                     将 actor_state 从 Pausing 切换为 Stopping
//!                     取消工具执行，并等待取消完成
//!                     回填一条带统一取消元数据的 ToolResult 进入 message
//!                     将 actor_state 从 Stopping 切换为 Stopped
//!                 }
//!                 else if 在等待过程中收到 Pause 命令或没有收到新的命令 {
//!                     在进入下一个循环前，将 actor_state 从 Pausing 切换为 Paused
//!                 }
//!                 进入下一个循环
//!             }
//!             if 在等待工具返回的过程中收到 Stop 命令 {
//!                 将 actor_state 从 Running 切换为 Stopping
//!                 取消工具执行，并等待取消完成
//!                 回填一条带统一取消元数据的 ToolResult 进入 message
//!                 将 actor_state 从 Stopping 切换为 Stopped
//!                 进入下一个循环
//!             }
//!             注：这两个 if 分支只是写在后面，不代表在后面执行
//!             注2：这两个 if 分支只针对同步工具
//!         }
//!     }
//!     ToolResult => {
//!         获取 message 中属于该 Agent 的尾部的所有 ToolCall 和 ToolResult ，取尚未有配对 ToolResult 的 ToolCall 中 index 最小者
//!         if 不存在 index 最小者（即每一个 ToolCall 都有配对 ToolResult ） {
//!             if inbox 中有属于该 Agent 的 User & cut_in=true 的消息 {
//!                 按 last_message is None 中的逻辑执行搬运
//!             }
//!             按 match last_message_type User 分支执行推理请求，但不再次按任意 User 检查搬运，否则普通排队消息会失去不插队的语义
//!         }
//!         else {
//!             按 match last_message_type ToolCall 分支执行工具调用
//!         }
//!     }
//!     Cot => 错误情况，直接退出 Actor
//!     Output => {
//!         按照 last_message is None 检查 inbox
//!         如果在该分支退出 Actor ，则发布 FinalOutput 事件
//!     }
//! }
//! ```
//!
//! 对各类异常情况，我们做如下处理：
//! 1. 持久化失败：执行异常失败流程
//! 2. 创建请求失败：
//!     2.1. 如果是连接超时、目标地址不可达或者目标端口拒绝等网络错误，则按规则重试，超过重试次数后执行标准失败流程
//!     2.2. 如果服务端返回 api key 无效，则立即执行标准失败流程
//!     2.3. 如果是服务端繁忙或其它服务端错误，则按规则重试，超过重试次数后执行标准失败流程
//! 3. SSE 中途失败：
//!     3.1. 如果是连接断开、整体请求超时或者两个 token 之间的时间超时等网络问题，则按规则重试，超过重试次数后执行标准失败流程
//! 4. 模型输出非法：不对输出做持久化操作，按规则重试，超过重试次数后执行标准失败流程
//! 5. 事件发布失败：理论上不可能出现（ AgentEventHub 的 topic 不存在），执行异常失败流程
//! 6. 等待工具交互期间交互被撤回：执行异常失败流程
//! 7. 不可能情况和其它 panic 执行异常失败流程
//!
//! 标准失败流程：设置 error 、发布 AgentUpdate 然后直接退出 Actor 不检查 inbox
//! 异常失败流程：不设置 error -> 不发布 AgentUpdate -> 直接退出 Actor 不检查 inbox -> panic -> catch_unwind -> 记录日志并请求入口协调者关闭服务器
//!
//! 关于退出 Actor ：
//! 不管是立即退出 Actor 还是检查 inbox 并退出 Actor ，退出时都需要在将 actor_running 设置为 false 的同时将 actor_state 设置为 NoActor
//!
//! 关于命令队列中的命令折叠：
//! 目前只有 Pause 、 Stop 和 Resume 这三个命令，我们每次将所有命令取出后只应用最新的那条命令

mod actor;
mod command;
mod error;
mod inference;
mod message;
mod state;
mod tool;

#[cfg(test)]
mod tests;

pub use actor::{SpawnAgentActorError, spawn_agent_actor};
pub use state::AgentActorState;
