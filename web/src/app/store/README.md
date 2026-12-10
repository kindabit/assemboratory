# React 状态核心（Conversation / Workspace）

这里实现与 React 组件解耦的 external store。组件通过
`useSyncExternalStore` 订阅不可变快照；逐 token 文本、流式工具调用和
TPS 不会进入全局 Context，也不会在每次 delta 时重建整棵组件树。

## 目录与导出

```text
src/features/conversation/model/      # 纯模型：消息合并、事件归并、TPS
src/features/conversation/store/      # external store、共享 rAF 调度、React hooks
src/features/agents/model/            # Agent 列表与纯函数树
src/features/agents/store/            # Agent 折叠状态 external store
src/app/store/                        # WorkspaceStore、默认依赖装配、React hooks
```

### `@/features/conversation/model`

- `createInitialConversationState(agentId)`
- `applySnapshotToState(state, snapshot)`
- `applyConversationEvent(state, event, options?)`
- `applyBootstrapEvents(state, events, snapshotMessageIds)`
- `applyHistoryPage(state, generation, before, history)`
- `beginHistoryRequest`、`failHistoryRequest`
- `mergeSnapshotMessages`、`mergeHistoryPage`、`normalizeMessages`
- `estimateDeltaTokens`、`ThroughputWindow`
- 类型：`ConversationState`、`LiveState`、`HistoryState`、`HISTORY_PAGE_SIZE`

`ConversationState` 是 store 对外的不可变快照：`messages`、`inbox`、
`asyncToolCalls`、`interactions`、`live`、`tps`、`connection`、
`connectionError`、`history`、`followOutput`、`messageVersion`、`revision`。
未变化的数组或对象保持原引用。

### `@/features/conversation/store`

- `ConversationStore`：单个 Agent 的会话连接与状态
- `FrameScheduler`、`sharedFrameScheduler`、`FrameDriver`
- React hooks：
  - `useConversationStore(store)`：只维护 retain/release
  - `useConversation(store)`：生命周期 + 完整快照
  - `useConversationSnapshot`、`useConversationSelector`
  - `useConversationMessages`、`useConversationMessageVersion`、
    `useConversationLive`、`useConversationConnection`、`useConversationHistory`
- `ConversationStoreDependencies`：`getSnapshot`、`getHistory`、
  `connectAgentEvents`，以及可注入的 `scheduler`、`timer`、`now`、
  `idleDisposeMs`、`reconnectDelayMs`
- `TimerApi`、`defaultTimer`、`reconnectDelay`

`useConversationSelector(store, selector, isEqual?)` 会缓存选中值；UI 可以
只订阅 `state.messages` 或 `state.live`，连接状态/TPS 更新不会让消息
列表重渲染。

### `@/features/agents/model`

- `buildAgentTreeRows(agents, collapsedIds)`：先序行、深度、是否有子级、
  是否折叠
- `upsertAgent`、`removeAgent`、`findAgent`
- `hasChildAgents`、`collectDescendantIds`、`wouldCreateAgentCycle`

树是纯函数：父节点晚于子节点到达、孤儿、自引用、循环都能处理；归档不
拆树，父级归档后子级仍保留原层级。

### `@/features/agents/store`

- `AgentTreeStore` / `sharedAgentTreeStore`：折叠集合的 external store
- `useAgentTreeSnapshot`、`useAgentCollapsed`

### `@/app/store`

- `WorkspaceStore`：providers、presets、Agent 列表、打开的分屏、服务器
  连接、初始化状态
- `createDefaultWorkspaceDependencies()`：把 `lib/api` 与 `lib/sse` 的
  命名导出接到 store
- `useWorkspace`、`useWorkspaceStore`、`useWorkspaceSelector`、
  `useWorkspaceSnapshot`
- `useAgents`、`useOpenAgentIds`、`useAgentTreeRows`
- `useAgentConversation`、`useAgentConversationSnapshot`

`WorkspaceState` 包含 `providers`、`presets`、`agents`、`openAgentIds`、
`serverConnection`、`initStatus`、`error`、`revision`。

## 每个 Agent 的生命周期

`ConversationStore` 严格执行：

1. 调用 `connectAgentEvents(agentId, handlers)`，等待 `ready`（读取循环
   已经启动）；
2. 请求 `getSnapshot(agentId)`；
3. 应用快照，然后按到达顺序合并初始化期间缓存的事件；
4. 进入 `connected`，之后的事件进入帧队列。

初始化缓存事件时，如果快照已经包含某次推理的最终消息，`MessageAppended`
不会再次追加，并会标记该次推理已落库；结束时丢弃临时 Cot/Output/ToolCall
delta，避免和最终消息重复。

断线、SSE lag 或解码错误触发 `reconnecting`：关闭旧订阅 → 延迟重连 →
重新订阅 → 重新请求快照。快照响应带连接代次，旧连接/旧快照的异步结果
不会写回。历史分页同时校验快照代次与最早消息游标。

`close()` 幂等：取消重连、关闭订阅、移除帧任务；关闭后仍可 `start()`。

### 快照合并规则

- 当前消息列表为空：采用快照，并按 20 条一页推断 `hasMore`；
- 快照与当前列表有交集：取并集，保留已加载旧页和分页状态；
- 完全不相交：替换为快照，避免留下无法由分页游标补齐的内部缺口。

## 引用计数与 StrictMode

组件使用 `useConversationStore` / `useConversation`，或
`WorkspaceStore.acquireConversation` / `releaseConversation`。

`retain()` 在 `0 → 1` 时启动连接；`release()` 在归零后延迟
`idleDisposeMs`（默认 250ms）关闭。React StrictMode 的
“挂载 → 卸载 → 再挂载”会在同一轮内 `retain → release → retain`，第二次
`retain` 取消延迟销毁，因此不会建立第二条有效连接。`WorkspaceStore` 使用
同样的机制管理服务器事件流。

## 共享帧调度

`sharedFrameScheduler` 由所有 Agent 共享。每个 Agent 注册一个 key，每帧
最多执行一次；基础间隔约 33.3ms（30fps）。一帧内所有回调总耗时超过
12ms 时，间隔增加 4ms（上限 100ms）；低于 6ms 时减少 2ms，逐步恢复。
没有待处理事件时不会持续调度。

Node/Vitest 使用 `ManualFrameDriver`/`FrameScheduler` 注入确定性的帧；
生产环境自动使用 `requestAnimationFrame`，没有 rAF 时回退到 setTimeout。

## 工作区与服务器事件

`WorkspaceStore.initialize()` 先订阅 `connectServerEvents`，等待 `ready`，
再并行拉取 providers/presets/agents，最后合并初始化期间缓存的
`AgentCreate` / `AgentUpdate` / `AgentDelete`。断线后自动重新订阅并刷新
列表。

- `openAgent(id)`：幂等打开分屏并 retain 对应会话；
- `closeAgent(id)`：移除分屏并 release 会话；
- `toggleAgent(id)`；
- `upsertAgent(agent)` / `removeAgent(id)`：服务器事件和本地结果共用；
- `ensureConversation(id)`：只创建不启动；
- `getConversation(id)`、`acquireConversation`、`releaseConversation`。

删除 Agent 会立即关闭并移除其会话，同时从 `openAgentIds` 中移除。

## 使用示例

```tsx
import {
  createDefaultWorkspaceDependencies,
  useAgentConversationSnapshot,
  useAgentTreeRows,
  useOpenAgentIds,
  useWorkspace,
  WorkspaceStore,
} from '@/app/store'

const workspace = new WorkspaceStore(
  createDefaultWorkspaceDependencies(),
)

function AgentPane({ agentId }: { agentId: string }) {
  const { snapshot } = useAgentConversationSnapshot(workspace, agentId)
  return (
    <div>
      <span>{snapshot.connection}</span>
      <span>{snapshot.tps?.toFixed(1)} tps</span>
      <pre>{snapshot.live.output}</pre>
      <ul>
        {snapshot.messages.map((message) => (
          <li key={message.id}>{message.text}</li>
        ))}
      </ul>
    </div>
  )
}
```

`WorkspaceStore` 通常由应用根组件创建一次，并通过 `useWorkspace(workspace)`
挂载生命周期。UI 滚动容器判断用户上翻后调用
`conversation.setFollowOutput(false)`，核心只保存该状态，不直接操作 DOM。

## 测试

```powershell
npx vitest run src/features/conversation/model `
  src/features/conversation/store `
  src/features/agents/model `
  src/app/store
```

覆盖：快照重叠/不相交、初始化 delta 丢弃、事件去重、历史代次/游标、
重连与过期响应、StrictMode 重复挂载、共享帧间隔降频/恢复、Agent 树。
