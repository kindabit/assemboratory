精修 agent 历史
agent 权限，工具权限，动态工具权限（这套东西可能没有这么简单，尤其是考虑到用户可以在运行中途动态授权或收回权限，需要和环境更新一起做）
每个 agent 单独的工作目录，在工作目录内的非 shell 调用不用审批，子智能体继承工作目录
[x] 在系统提示词内嵌入当前可见的智能体预设
服务端设置（工具是否需要审批）
跨 Agent 的自动注入的用户提示词

auto
审批
统计
opencode go

agent 之间的可见性， agent 之间互相发送消息
~~WebFetch~~ 、 ~~Grep~~ 、 ~~Glob~~ 、 ~~Replace~~ 、 ~~Write~~ 、 WebSearch 、 ~~Question~~ 、 Skill 、 MCP 、 Automation 、 Todo
会话内检索（在做完上下文压缩以后再做）
Code Mode
检测思维链没有进上下文的情况
一个辅助模型用于自动化审批

提示模型新的内置工具和新的 mcp 工具（环境更新提示）

[x] 用模板引擎处理 web_fetch.md

shells 是否可以用常量替代？需要在运行时探测

leptos 的组件定义能力，能否在某个 crate 里定义组件，然后在另一个 crate 里使用这个组件？（ mcp 配置 ui 界面）

知道当前有哪些异步 shell 的工具正在运行，给模型取消某个 shell 的能力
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

# 下一轮重构目标

解决单元测试需要新开接口的问题（污染代码）
从上到下全都需要访问持久层，工具需要访问，发送请求也要
辅助模型也要有自己的 Agent Actor ，不然辅助模型没办法执行工具
模块职责已经开始互相渗透了，由于 provider 访问不了持久层， initial_tools 只能放在 agent actor 里处理，但这本不应该由 agent actor 负责
工具可能要拿出去做成一个独立的 crate ，工具需要的依赖在污染主 crate 的依赖
插件化，尤其是 Actor 和缓存保活，应该避免并发，可能需要在 Actor 外面再套一层东西
把 Actor 再拆细一些？会不会导致对 sqlite 的吞吐量太大？
我需要写一份前端文档，着重界面的简单性和可测试性
我需要写更清晰的伪代码
提示模型新的环境变更（如 AGENTS.md 发生变化、工具列表发生变化）
Agent 定期唤醒和条件唤醒
我可能要分两个产品，一个是用户个人的多 agent 工作平台，主打单机运行，一个是允许无人值守运行的 agent 工作平台，偏运维和自动化
更精细的用量统计
更清晰的功能文档
更统一的文案管理
更清晰的工具调用流程
