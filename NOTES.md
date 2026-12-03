[-] 异步工具调用，通知机制， Stop 取消机制，如何处理 Pause
info 日志没有显示在终端内
推理失败时手动重试，手动启动 actor
更改模型名称和预设名称
inbox 排队和插队，用 System 代替 User 去承载异步工具调用结果
modality 可能需要细化到 mime ，不确定不同模型是否接受不同格式的媒体文件
添加单元测试要求，然后审查所有单元测试
文件浏览和编辑
多服务器互联与网络拓扑
客户端使用证书才能连接服务端
服务端之间互联也需要证书
显示 usage ，实时 tps
统计数据
系统提示词
release 模式下对工具调用的 catch_unwind 是否能生效？
每个 agent 单独的工作目录
agent 之间的可见性， agent 之间互相发送消息
不要用 User 信息承载异步工具执行结果
powershell 和 cmd 的中文输出乱码问题
读取媒体文件的工具
统一管理提示词文案（和系统提示词一起做）
事件同步失败：{}
子代理工具

# 待回答问题

考虑在推理请求的连接建立阶段相应 Pause 或 Stop 命令

Agent Actor 的部分错误需要写入 error 字段并发布 AgentUpdate 事件（ error 字段是否还有意义？）

关于归档的遗留问题：
是否允许在 inbox 中存在 User 时归档？归档时是否应该清空命令队列？是否应该清空事件队列？解除归档时若 inbox 中有 User 是否应该启动 Actor ？
是否有可能出现“已有输入但 Actor 离线”的 Agent ？

关于启动恢复：是否需要恢复处于 offline 状态的 Agent ？

操作失败时的回滚补偿： Agent 创建失败时的回滚补偿？其它行为的回滚补偿？

actor 内的致命错误应不应该重置 actor_running 和 actor_state ？应不应该设置 error 字段？应不应该广播 AgentUpdate 事件？

从 inbox 到 message 的迁移需要分批吗？

Pausing 时重试应不应该进入 Paused 状态？

# 方法论

除非用户明确要求，否则不留用不到的代码

# 解决痛点

不能暂停
中文提示词
缓存保活
