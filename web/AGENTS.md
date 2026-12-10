# Assemboratory Web

React + TypeScript + Vite 的多 Agent 工作台。后端业务 HTTP/SSE 契约与前端解耦，生产静态文件由 Rust 后端在根路径托管。

## 开发

```powershell
# 项目根目录
cargo run

# web 目录
npm install
npm run dev
```

Vite 使用 `127.0.0.1:5173`，base 为 `/`，开发时 `/api` 代理到 `127.0.0.1:4000` 并去掉前缀。访问 `http://127.0.0.1:5173/`。

## 生产

```powershell
# web 目录
npm run build

# 项目根目录
cargo run
```

后端从 `web/dist` 托管前端，访问 `http://127.0.0.1:4000/`。Vite 会清空并重新生成 `dist`，不要手工编辑构建产物。

## 结构

```text
src/
    app/                 # 根组件、Provider、工作台布局和 WorkspaceStore 组合
    components/ui/       # 本地维护的 shadcn 风格组件，交互基于 Base UI
    features/
        agents/          # Agent 树、创建、配置和生命周期
        conversation/    # 对话 external store、流式合流、消息、输入和工具交互
        files/           # 文件树与 Monaco ESM
        markdown/        # Streamdown/remend 及官方富块插件
        media/           # 附件预览与历史媒体
        presets/         # Agent 预设和共享 Provider 配置字段
        settings/        # 输入设置与 localStorage
        usage/           # 用量统计
    lib/                 # HTTP、SSE、className 等无 UI 工具
    styles/              # 跨 feature 的样式
    test/                # Vitest 全局设置
    types/               # 后端 DTO 和事件联合类型
```

组件负责视图和交互；网络请求不放在渲染中，mutation 只由明确事件触发。SSE、快照合流和逐帧调度由框架无关 store 处理，React 通过订阅读取快照。不要在全局 Context 中保存逐 token 更新的文本。

## 主要依赖

- React 19、Vite、TypeScript
- shadcn/ui 本地组件 + Base UI primitives + Tailwind CSS
- Streamdown + remend，以及 code/math/mermaid/cjk 插件（当前使用默认行为）
- Monaco Editor ESM，Worker 由 Vite 打包
- Vitest + Testing Library

## 消息渲染约定

- Agent 输出使用 Streamdown 默认行为。
- 用户消息不经过 Markdown：来源行单独显示，正文用 `white-space: pre-wrap` 保留换行，标记按原文展示。
- 当前未实现 holdback、块签名 diff、DOM 文本追加、CJK/emoji/裸链接、URL/SVG 白名单和自定义 Mermaid 弹窗；只有明确需要时才单独补充。

## 检查

```powershell
npm run typecheck
npm test
npm run lint
npm run build
```

生产环境请求直接使用原始 API 路径；开发环境使用 `/api`。所有 mutation 必须带 `X-Request-Id`，SSE 使用 POST fetch + ReadableStream，不能改成 EventSource。
