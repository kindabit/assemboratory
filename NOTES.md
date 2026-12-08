agent 之间的可见性， agent 之间互相发送消息
~~WebFetch~~ 、 ~~Grep~~ 、 ~~Glob~~ 、 ~~Replace~~ 、 ~~Write~~ 、 WebSearch 、 ~~Question~~ 、 Skill 、 MCP 、 Automation 、 Todo
会话内检索（在做完上下文压缩以后再做）
Code Mode
精修 agent 历史
检测思维链没有进上下文的情况
一个辅助模型用于自动化审批
agent 权限，工具权限
在系统提示词内嵌入当前可见的智能体预设

隐藏 shell 命令行

提示模型新的内置工具和新的 mcp 工具

知道当前有哪些异步 shell 的工具
常驻用户提示词
用更合理的方式实现 tag
支持：
    opencode go （opencode go 的特殊请求头 x-opencode-session）
    kimi code
    minimax
    deepseek
用 json schema 库去定义参数并对参数进行校验

[-] 异步工具调用，通知机制， Stop 取消机制，如何处理 Pause
info 日志没有显示在终端内
推理失败时手动重试，手动启动 actor
更改预设名称
modality 可能需要细化到 mime ，不确定不同模型是否接受不同格式的媒体文件
添加单元测试要求，然后审查所有单元测试
为前端添加服务器文件浏览和编辑功能
多服务器互联与网络拓扑
客户端使用证书才能连接服务端
服务端之间互联也需要证书
显示 usage ，实时 tps ，显示缓存命中率
统计数据
release 模式下对工具调用的 catch_unwind 是否能生效？
每个 agent 单独的工作目录，在工作目录内的非 shell 调用不用审批，子智能体继承工作目录
powershell 和 cmd 的中文输出乱码问题
上下文压缩

记录所有 provider 的 usage

采用更优的数据类型来表达一个 token ，一个 token 往往很短，不使用 String 可以避免一次内存分配

数据库内文本压缩（文本应该有极高压缩率）

超时时间应该极长（一小时超长思维链）

网络请求，流式请求的总超时时间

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
自动重试机制孱弱
多服务器不能互联
