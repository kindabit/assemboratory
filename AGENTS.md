# 项目基本信息

名称： assemboratory
状态：开发初期

# 项目结构

src/
    entrance/
        http/
        http.rs # http 接口
    service/
        agent_actor/
        cache_heartbeat/
        persistence/
        prompt/ # 提示词模板
        provider/
        provider_store/
        tool_store/ # 各个工具的描述与具体实现
            built_in/
            built_in.rs # 内置工具定义
            mcp.rs # 远程 MCP 配置、连接、工具发现与调用
            types.rs
            util.rs
        agent_actor.rs # Agent 推理循环、事件发布与命令处理
        agent_command_hub.rs # per-agent “客户端 -> 服务端” Agent 命令上传
        agent_event_hub.rs # per-agent “服务端 -> 客户端” Agent 事件广播
        async_tool_supervisor.rs # 异步工具调用监管
        cache_heartbeat.rs # 缓存保活
        inference_request.rs # 请求参数组装
        persistence.rs # 数据库持久化
        prompt.rs # 提示词统一管理
        provider_store.rs # 推理服务供应商元数据
        provider.rs # 推理服务接口访问
        secret_store.rs # 操作系统 keyring
        server_event_hub.rs # 单 topic “服务端 -> 客户端”服务器事件广播
        tool_store.rs # 工具清单、工具交互、工具预检与工具调用
    system/
        accepted_request.rs # 请求去重
        agent_preset.rs # Agent Preset 的增删改查
        agent.rs # Agent 创建、归档、解除归档、删除和调整缓存保活时限
        blob.rs # 二进制媒体文件及预览下载
        command_agent.rs # 向 Agent 发送命令
        listen_agent_event.rs # 监听 Agent 事件、获取 Agent 快照与历史
        listen_server_event.rs # 监听服务器事件、获取 Agent 列表
        message_agent.rs # 向 Agent 发送消息与启动 Actor
        provider.rs # Provider 元数据获取
        server_directory.rs # 服务端目录与文件浏览、UTF-8 文本读写及 hash 冲突校验
        tool_interaction.rs # 工具交互的结算与查询
    entrance.rs
    lib.rs
    logging.rs
    main.rs
    service.rs
    system.rs
    types.rs # 暂不归类的类型
web/ # React + TypeScript + Vite

## 宏观职责划分

软件总入口：
- src/main.rs
- src/lib.rs

附属设施：
- src/logging.rs

软件功能核心：
- src/types.rs
- src/system.rs, src/system/
- src/service.rs, src/service/

接口层：
- src/entrance.rs, src/entrance/

http 接口层：
- src/entrance/http.rs, src/entrance/http/, web/

# 环境变量

ASSEMBORATORY_DATABASE_URL 覆盖默认数据库文件路径
ASSEMBORATORY_HTTP_ADDR 覆盖监听 ip 和端口

# 备忘

/blob/get-media 是 get 接口，支持 byte range

错误类型按具体行为细分，而不是整个模块共用一个错误类型

如果工具在执行过程中需要操作 System ，只能调用公开接口（避免耦合程度太深）

# 方法论

除非用户明确要求，否则不留用不到的代码
