# Assemboratory Web

Assemboratory 的 React 多 Agent 工作台。后端业务 HTTP/SSE 契约与前端解耦，生产静态文件由 Rust 后端在根路径托管。

## 技术栈

- React 19 + TypeScript + Vite
- shadcn/ui 本地组件 + Base UI + Tailwind CSS
- Streamdown + remend，以及官方 code/math/mermaid/cjk 插件
- Monaco Editor ESM + Vite workers
- Vitest + Testing Library

## 开发

```powershell
# 项目根目录
cargo run

# web 目录
npm install
npm run dev
```

访问 <http://127.0.0.1:5173/>。开发服务器把 `/api` 代理到 `127.0.0.1:4000` 并去掉前缀。

## 生产

```powershell
# web 目录
npm run build

# 项目根目录
cargo run
```

访问 <http://127.0.0.1:4000/>。后端从 `web/dist` 托管前端。

## 检查

```powershell
npm run typecheck
npm test
npm run lint
npm run build
```

## 界面

界面是唯一的深色主题：接近黑色的中性底色，深蓝主题色只用于按钮、选中态和焦点环等小面积位置。侧栏和引导页上有一层静态的星光点阵，只有最亮的几颗会缓慢明暗变化；系统开启“减少动态效果”时完全静止。

Agent 的全部操作集中在侧栏列表项的菜单里（分屏、运行控制、文件、配置、缓存保活、归档、删除），分屏标题栏只保留状态、运行控制、文件和关闭。

## 状态设计

`WorkspaceStore` 管理低频的 Agent 列表、Provider、预设和服务器连接。每个 Agent 的 `ConversationStore` 独立管理订阅、快照、历史、流式 delta 和重连，React 通过 `useSyncExternalStore` 订阅。共享 `requestAnimationFrame` 调度器限制高频更新，避免把逐 token 文本放进全局 Context。

## 消息渲染约定

Agent 输出使用 Streamdown 默认行为。用户输入不经过 Markdown：来源行单独显示，正文保留原始换行与标记。工具调用与工具结果默认折叠。当前未实现的富文本补丁按需单独补充。

详细结构和维护说明见 `AGENTS.md`。
