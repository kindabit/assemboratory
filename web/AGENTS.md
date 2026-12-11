# Assemboratory Web

React + TypeScript + Vite 的多 Agent 工作台。后端业务 HTTP/SSE 契约与前端解耦，生产静态文件由 Rust 后端在根路径托管。

## 开发

```powershell
# 项目根目录
cargo run

# web 目录
pnpm install
pnpm run dev
```

Vite 使用 `127.0.0.1:5173`，base 为 `/`，开发时 `/api` 代理到 `127.0.0.1:4000` 并去掉前缀。访问 `http://127.0.0.1:5173/`，会按设备跳到 `/desktop` 或 `/mobile`。

## 生产

```powershell
# web 目录
pnpm run build

# 项目根目录
cargo run
```

后端从 `web/dist` 托管前端，访问 `http://127.0.0.1:4000/`，会按设备跳到 `/desktop` 或 `/mobile`。Vite 会清空并重新生成 `dist`，不要手工编辑构建产物。

## 结构

```text
src/
    main.tsx             # 入口：按地址前缀选择桌面端、移动端或入口选择页
    entry.ts             # 入口分流：两套界面的地址前缀与判断
    lazyApps.ts          # 桌面端与移动端外壳的按需加载
    RootEntry.tsx        # 根路径跳转脚本没有执行时的入口选择页
    app/                 # 桌面端应用外壳
        App.tsx          # Provider 组合
        AppErrorBoundary.tsx
        atmosphere/      # 氛围背景：星光点阵与引导页光柱（纯函数生成、组件与样式）
        store/           # WorkspaceStore、默认依赖装配、生命周期 hook
        toast/           # 通知 Provider、Context 与展示
        workspace/       # 工作台布局：侧栏、引导页、对话框宿主、WorkspaceProvider
    mobile/              # 移动端应用外壳（路由与页面独立于桌面端）
        MobileApp.tsx    # Provider 组合、静态氛围背景、路由分发
        router/          # 极简 History 路由（地址解析、导航守卫、hooks）
        viewport/        # 可见视口跟踪（输入法）与全屏
        atmosphere/      # 静态的深海星光背景
        components/      # 触控原语：顶部栏、按钮、底部面板、选择字段、全屏按钮、通知
        hooks/           # 滚动位置恢复
        agents/          # 单个 Agent 的操作面板（运行控制、配置、缓存保活入口）
        pages/           # Agent 列表、新建、对话、文件浏览、文件编辑、配置、缓存保活
        chat/            # 消息、实时输出、工具交互、附件与输入框
        files/           # 目录列表、CodeMirror 编辑器
        styles/          # 移动端基础样式与表单原语
    components/ui/       # 设计系统原语，公开入口是 index.ts
    features/            # 业务功能，每个 feature 用 index.ts 暴露公开 API
        agents/          # Agent 列表与操作菜单、创建、配置、运行控制
        conversation/    # 对话 external store、流式合流、消息、输入和工具交互
        files/           # 文件树与 Monaco ESM
        markdown/        # Streamdown/remend 及官方富块插件
        media/           # 附件预览与历史媒体
        presets/         # Agent 预设和共享 Provider 配置字段
        settings/        # 输入设置与 localStorage
        usage/           # 用量统计
    lib/                 # HTTP、SSE、错误文本、异步资源、外部 store 订阅等无 UI 工具
    styles/              # 设计令牌、全局基础样式与 Tailwind 入口
    test/                # Vitest 全局设置与共享测试替身
    types/               # 后端 DTO 和事件联合类型
```

## 约定

- **分层**：`app` 组合 `features`，`features` 使用 `components/ui` 与 `lib`，`lib` 和 store 不依赖 React 组件。store 之间通过具体文件互相引用，不经过带 UI 的入口。
- **公开 API**：每个 feature 的 `index.ts` 只导出其它模块真正使用的部分；没有调用方的函数、hook 和类型不保留。
- **异步读取**：统一使用 `lib/useAsyncResource`，由它处理加载状态、错误、过期响应和重试。
- **错误文本**：统一使用 `lib/errorMessage` 把任意抛出值转成可展示的文本。
- **状态**：组件负责视图和交互；网络请求不放在渲染中，mutation 只由明确事件触发。SSE、快照合流和逐帧调度由框架无关 store 处理，React 通过订阅读取快照。不要在全局 Context 中保存逐 token 更新的文本。
- **样式**：颜色、圆角、字体和阴影只在 `styles/tokens.css` 定义。设计系统原语与对话框使用 Tailwind 工具类；常驻布局（工作台、分屏、输入框、列表）使用同目录的语义 CSS 文件并引用令牌。
- **主题**：只有深色一套主题。代码高亮与 Mermaid 主题固定为深色（`features/markdown/MarkdownView.tsx`），Monaco 主题在 `features/files/components/MonacoEditor.tsx`。
- **测试**：与被测文件同目录，命名为 `*.test.ts(x)`；共享替身放在 `src/test/fakes.ts`，移动端页面的测试支架在 `src/test/mobile.tsx`。

## 入口与移动端

桌面端与移动端在同一份构建里，地址前缀不同，页面、路由和交互各自独立：

- **入口**：根路径只是跳转入口，由 `index.html` 里的内联脚本在应用包加载之前按设备跳转（手机 → `/mobile`，其余 → `/desktop`）。脚本不执行时 `main.tsx` 渲染 `RootEntry`。前缀常量在 `entry.ts`，内联脚本的行为由 `entry.test.ts` 覆盖。地址前缀本身就是“当前是哪一端”的唯一依据，不保存任何偏好。
- **路由**：移动端全部挂在 `/mobile` 之下（列表、新建、对话、文件浏览、文件编辑、Agent 配置、缓存保活），地址与路由对象之间的转换是 `mobile/router/routes.ts` 里的纯函数。桌面端没有内部路由，挂在 `/desktop` 之下。
- **共用范围**：`lib`、`types`、`app/store`、`app/toast`、各 feature 的 model/store/hooks，以及不需要任何改动的叶子原语（`Spinner`、`StatusDot`、`Badge`、`Notice`、`EmptyState`、`MarkdownView`）。为移动端补充公开导出只做加法，不改桌面端组件的签名。
- **专用组件**：桌面端组件只要需要新属性或新的尺寸才能在手机上用，就在 `mobile/` 下另写一个，不去改桌面端组件，也不靠覆盖桌面端 CSS 凑合。
- **视口**：根容器的高度和位置来自 `visualViewport`（`mobile/viewport`），输入法弹出时整个应用收缩到可见区域，底部操作区贴着输入法上沿；不使用 `100vh`/`100dvh` 布局。输入框字号不小于 16px，避免 iOS 聚焦时放大页面。
- **氛围**：只有静态的海面微光、渐变和星点，没有光柱和明暗动画；不使用 `backdrop-filter`，动画只保留按压反馈与必要的加载指示。
- **编辑器**：CodeMirror 6（`mobile/files`），语言支持按需加载；会话与编辑器页面都按需加载。
- **功能范围**：新建 Agent、Agent 列表、与 Agent 对话（含运行控制、工具交互、附件）、浏览与编辑文件、配置 Agent（模型、API Key、网络、重试、自动审批）、缓存保活；没有分屏、用量统计、预设管理、归档与删除。运行控制、配置与缓存保活的入口在对话页右上角和列表卡片的“更多”面板里。配置与缓存保活表单只复用 `features/presets` 的纯函数，表单本身是移动端专用组件。

## 主要依赖

- React 19、Vite、TypeScript
- shadcn/ui 本地组件 + Base UI primitives + Tailwind CSS
- Streamdown + remend，以及 code/math/mermaid/cjk 插件
- Monaco Editor ESM（桌面端），Worker 由 Vite 打包
- CodeMirror 6（移动端编辑器）
- Vitest + Testing Library

## 消息渲染约定

- Agent 输出使用 Streamdown 默认行为。
- 用户消息不经过 Markdown：来源行单独显示，正文用 `white-space: pre-wrap` 保留换行，标记按原文展示。
- 工具调用与工具结果默认折叠，摘要显示参数或结果的第一行，点击展开全文。
- 当前未实现 holdback、块签名 diff、DOM 文本追加、CJK/emoji/裸链接、URL/SVG 白名单和自定义 Mermaid 弹窗；只有明确需要时才单独补充。

## 检查

```powershell
pnpm run typecheck
pnpm test
pnpm run lint
pnpm run build
```

生产环境请求直接使用原始 API 路径；开发环境使用 `/api`。所有 mutation 必须带 `X-Request-Id`，SSE 使用 POST fetch + ReadableStream，不能改成 EventSource。
