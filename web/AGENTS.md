# Assemboratory Web

基于 Leptos（CSR）与 Trunk 的多 Agent 工作台。API 路径与项目根目录的 `src/entrance/http.rs` 对应。

## 项目结构

```text
web/
    Cargo.toml # workspace 中的 Web 包与依赖配置
    Trunk.toml # 构建、开发服务器及 /api 代理配置
    index.html # Trunk HTML 入口
    styles.css # 全局样式、分屏布局与响应式样式
    styles/markdown.css # Markdown 正文、代码块、公式、表格与图表样式
    vendor/ # katex.min.js/.css 与 mermaid.min.js（Trunk 复制）
    fonts/ # KaTeX 字体（Trunk copy-dir）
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
        markdown/
            mod.rs # 公开 API：MarkdownRenderer / MarkdownView
            document.rs # 扣留、愈合、全量解析、块签名 diff（纯逻辑）
            segment.rs # pulldown-cmark → 顶层块、范围、签名（纯逻辑）
            heal.rs # remend 集成 + 强调定界符匹配与愈合（纯逻辑）
            cjk.rs # CJK 强调、裸链接（纯逻辑）
            emoji.rs # emoji 短码（纯逻辑）
            model.rs # RenderNode 树与事件映射（纯逻辑）
            sanitize.rs # URL、属性、SVG 白名单（纯逻辑）
            highlight.rs # syntect 适配与缓存
            dom.rs # web-sys 增量挂载、代码块快路径、复制按钮
            math.rs # KaTeX 适配
            diagram.rs # mermaid 懒加载、渲染与竞态保护
            icons.rs # Lucide 图标常量
            view.rs # MarkdownView（历史消息）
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

## Agent 工作目录

新建根 Agent 时必须通过内联目录选择器选择服务端工作目录 `cwd`，创建后不可修改；子 Agent 在服务端继承父 Agent 的目录。目录选择器从文件系统根开始，Windows 虚拟根展示盘符，不支持手动输入或创建目录。浏览使用只读接口 `POST /server/list-directory`，`path=null` 表示平台根目录，响应中的 `can_go_up` 区分 Windows 盘符根与虚拟根。已选目录和正在浏览的目录是独立状态，只有点击“选择当前目录”才会更新待提交的 `cwd`。

文件工具的相对路径、搜索工具的缺省路径、Shell 初始目录以及 `web_fetch` 的 `temp` 缓存目录均以 Agent 的 `cwd` 为基准；该值同时写入创建时的系统提示词。配置弹窗和分屏标题只读展示 `cwd`，配置更新接口不接受该字段。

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

所有 Agent 共用一个 `requestAnimationFrame` 调度器，每个 Agent 最多约 30 次/秒写 DOM。Cot 与 Output 在一个渲染帧内先合并 delta，再追加 Text 节点；不会在每个 delta 上重建消息列表或替换完整长文本。用户向上翻阅时停止自动跟随滚动。历史分页按插入前的最早消息锚点补偿滚动位置，并通过快照代次与游标丢弃过期响应；重连快照与当前消息相交时保留已加载旧页。断线、SSE lag 或解码错误会触发“重新订阅 + 重新快照”的恢复流程；关闭分屏会主动取消 SSE。

调度器会记录一帧内所有 Agent 渲染回调的耗时：超过约 12ms 时临时拉长帧间隔，恢复后再逐步回到 30fps。

## Markdown 增量渲染

Agent 的 Output/Cot 与历史消息都经过 `markdown/`：每帧重新解析缓冲文本，按顶层块计算双哈希签名，只重建第一个变化块及其后的 DOM。未闭合的代码围栏（包括引用块、列表里的嵌套代码）用 `Text::append_data` 追加；普通段落只有末尾文本增长时也直接追加文本节点，避免整段重建，保留选区和滚动位置。

流式愈合只作用于最后一个块：`heal.rs` 调用 `remend` 处理链接、行内代码、块级公式、setext 标题、单波浪号和比较运算符，并移植上游的强调定界符匹配来闭合粗体/斜体/删除线；代码块不愈合。`document.rs` 还会扣留裸列表标记、未完成的围栏行和正在输入的表格分隔行，避免闪烁。

`cjk.rs` 在 `Text` 事件上处理 CJK 强调（如 `**注意：**中文`、`中文_斜体_中文`）、裸链接（`http(s)://`、`www.`、`mailto:`）与 CJK 标点边界；`emoji.rs` 把 `:rocket:` 替换为 🚀。这两步只作用于正文文本，不进入代码、行内代码或数学。

富块：闭合的代码围栏用 syntect 高亮并带语言标签/复制按钮，引用块和列表里的代码块也走同一套渲染与追加快路径；公式通过 `vendor/katex.min.js` 渲染；mermaid 只在围栏闭合后懒加载 `vendor/mermaid.min.js`，以 `securityLevel: "strict"` 渲染并净化 SVG，点击图表（或聚焦后按 Enter/Space）会用宽弹窗显示大图；弹窗默认按 SVG 原始尺寸显示，并支持适应宽度与 50%–300% 缩放，切换时保持弹窗高度不变，底部可查看源码；表格横向滚动；脚注、任务列表、GFM 提示块和图片（懒加载、`no-referrer`）都有对应结构。原始 HTML 一律按文本转义，链接/图片 URL 走白名单。mermaid 使用 `base` 主题和工作台米色/砖红/绿色调色板，gitGraph 分支、mindmap 分层和流程图节点都统一配色；SVG 净化后仍保留内部样式。

纯逻辑模块（`document`、`segment`、`heal`、`cjk`、`emoji`、`model`、`sanitize`）不依赖 DOM，`cargo test` 在主机上验证分块无关性、最终一致性、无未闭合标记、安全清单与性能护栏。第三方来源与许可见 `src/markdown/THIRD_PARTY_NOTICES.md`。

待结算的工具交互与异步工具调用一样按 ID 去重合并：快照提供初始列表，`NewInteraction` / `InteractionResolved` 事件增量更新。交互按变体渲染在对应 Agent 分屏的异步工具列表下方，用户操作后调用 `POST /agent/resolve-tool-interaction` 结算，结算成功后卡片随 `InteractionResolved` 事件消失，期间按钮保持禁用。

## 检查

```powershell
cargo test                       # 在 web/ 中：SSE、协议和设置单元测试
trunk build                      # WASM 集成构建
cargo test                       # 在项目根目录：后端回归测试
```
