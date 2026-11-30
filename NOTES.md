# 功能清单

agent_preset 管理 # 已完成
agent 管理
    - 创建 agent # 已完成
    - message_agent # 已完成
    - command_agent # 已完成
    - 归档、解除归档、删除、列表 # 已完成
    - agent 历史、监听 agent 事件 # 已完成
    - agent 列表、监听服务器事件 # 已完成
启动时自动恢复 # 已完成

agent 配置能力 # 已完成
获取 provider 元信息 # 已完成
非法 ToolCall 参数直接转换成 ToolResult 返回给模型 # 已完成
工具 panic 局部隔离 # 已完成
System 缺少 shutdown 能力 # 已完成
删除 AgentList 事件 # 已完成
缺少校验： # 已完成
- Agent／Preset 名称非空及 trim
- Key 非空、可作为 HTTP Header
- 网络超时值非零
- 消息文本非空
- 媒体 MIME、空文件及图片／音频／视频大小限制
- WebP 预览格式、文件头和大小限制

网络错误或模型输出异常时的重试机制
在 http 层，接口调用应该在独立 tokio 任务中进行，并且应该实现通用的请求去重机制
考虑在推理请求的连接建立阶段相应 Pause 或 Stop 命令

Agent Actor 的部分错误需要写入 error 字段并发布 AgentUpdate 事件，启动 Agent Actor 时需要清空 error 字段并发布 AgentUpdate 事件。

关于归档的遗留问题：
是否允许在 inbox 中存在 User 时归档？归档时是否应该清空命令队列？是否应该清空事件队列？解除归档时若 inbox 中有 User 是否应该启动 Actor ？
是否有可能出现“已有输入但 Actor 离线”的 Agent ？

关于启动恢复：是否需要恢复处于 offline 状态的 Agent ？

操作失败时的回滚补偿： Agent 创建失败时的回滚补偿？其它行为的回滚补偿？

agent 列表和 agent preset 列表的排序

actor 内的致命错误应不应该重置 actor_running 和 actor_state ？应不应该设置 error 字段？应不应该广播 AgentUpdate 事件？

InferenceFinished 应该带一个 error 属性

blob 加载应该使用 substr ，而不是直接加载完整 blob 进入内存

应该通过数据库条件更新抢占 Actor 启动

删除 Agent 时，应该通过子查询删除历史消息

从 inbox 到 message 的迁移需要分批吗？
