# Assemboratory Web

基于 Leptos（CSR）与 Trunk 的多 Agent 工作台。API 路径与项目根目录的 `src/entrance/http.rs` 对应。

## 项目结构

```text
web/
    Cargo.toml # workspace 中的 Web 包与依赖配置
    Trunk.toml # 构建、开发服务器及 /api 代理配置
    index.html # Trunk HTML 入口
    styles.css # 全局样式、分屏布局与响应式样式
    AGENTS.md # 本文档
    src/
        main.rs # WASM 入口与 Leptos 挂载
        app.rs # 全局状态、侧栏、工作区与服务器事件监听
        api.rs # HTTP 请求、SSE 解码及断线事件传输
        attachments.rs # 图片 WebP 预览生成
        components.rs # UI 组件模块声明
        components/
            agent_panel.rs # Agent 分屏、消息列表、输入及粘贴附件
            dialogs.rs # 设置、预设和 Agent 配置对话框
            interaction.rs # 工具交互的渲染与结算
            media.rs # 历史小图、原文件预览与下载
        conversation.rs # 快照/事件合并与共享 30fps DOM 调度
        models.rs # 与后端对应的 DTO 和事件类型
        settings.rs # 编辑器设置及 localStorage 持久化
```

`dist/` 是 Trunk 构建产物。Cargo 使用 workspace 根目录的 `Cargo.lock` 和 `target/`，构建产物均不纳入版本控制。

## 开发

先安装 `wasm32-unknown-unknown` target 与 Trunk，然后启动两个进程：

```powershell
# 项目根目录
cargo run

# 另一个终端
trunk serve --config web/Trunk.toml
```

也可以直接在 `web/` 中运行 `trunk serve`。访问 <http://127.0.0.1:8080>。开发服务器将同源 `/api` 请求流式代理到 `127.0.0.1:4000`，不需要跨域预检；API Key 只提交给服务端，不进入 localStorage。

## 生产

```powershell
trunk build --config web/Trunk.toml --release=true
cargo run --release
```

后端会从 `web/dist` 托管静态文件，直接访问 <http://127.0.0.1:4000>。

## 编辑器行为

- 默认 `Enter` 换行、`Ctrl + Enter` 发送；可切换为 `Enter` 发送、`Shift + Enter` 换行。
- 默认 `Tab` 插入 4 个空格；可切换为原始 Tab，或 1–8 个空格。
- 输入法组词（IME composing）期间不会误发送。
- `Ctrl + V` 可粘贴文本或附件；图片有待发送缩略图，附件支持放大预览，已发送媒体也可预览/下载。
- 只有编辑器偏好保存在 localStorage；Agent、分屏状态与凭据都不在浏览器持久化。

## 媒体

附件必须匹配当前模型的 `input_modalities`；`Text` 仅表示提示词能力，不代表支持文本文件上传。文件选择、粘贴和发送前都会校验，服务端也会在写入 inbox 前拒绝不支持的媒体。上传图片时会生成符合服务端限制的 WebP `preview`，历史消息会直接显示该小图。WebP 通过 `GET /blob/get-preview/{media_id}` 直接交给 `<img src>`，不经过 WASM 或 Object URL。只有点击“预览原文件”时才读取实际 `blob`。原始媒体通过 `GET /blob/get-media/{media_id}` 交给浏览器，支持标准 `Range: bytes=...`、真实 MIME 和 206 响应；两种媒体读取均不使用 POST。

## 实时事件与渲染

每个 Agent 面板都严格执行：**建立 SSE 订阅并启动读取 → 请求快照 → 合并初始化期间缓存的事件**。服务端在订阅成功时立即发送不含数据的 SSE 注释，避免 Firefox 等到 keep-alive 才完成 `fetch()`。消息与 inbox 按 ID 去重；若快照已包含一次推理的最终消息，则合并时丢弃对应的临时 delta，防止重复显示。

所有 Agent 共用一个 `requestAnimationFrame` 调度器，每个 Agent 最多约 30 次/秒写 DOM。Cot 与 Output 在一个渲染帧内先合并 delta，再追加 Text 节点；不会在每个 delta 上重建消息列表或替换完整长文本。消息卡片使用 `content-visibility: auto` 跳过不可见内容的绘制，用户向上翻阅时停止自动跟随滚动。断线、SSE lag 或解码错误会触发“重新订阅 + 重新快照”的恢复流程；关闭分屏会主动取消 SSE。

待结算的工具交互与异步工具调用一样按 ID 去重合并：快照提供初始列表，`NewInteraction` / `InteractionResolved` 事件增量更新。交互按变体渲染在对应 Agent 分屏的异步工具列表下方，用户操作后调用 `POST /agent/resolve-tool-interaction` 结算，结算成功后卡片随 `InteractionResolved` 事件消失，期间按钮保持禁用。

## 检查

```powershell
cargo test                       # 在 web/ 中：SSE、协议和设置单元测试
trunk build                      # WASM 集成构建
cargo test                       # 在项目根目录：后端回归测试
```
