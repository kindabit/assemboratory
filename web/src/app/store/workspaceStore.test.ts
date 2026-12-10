import { describe, expect, it, vi } from 'vitest'

import type {
  Agent,
  AgentEvent,
  AgentPreset,
  AgentSnapshot,
  Provider,
  ServerEvent,
} from '@/types/contract'

import {
  deferred,
  FakeConnector,
  FakeTimer,
  flushMicrotasks,
  message,
  ManualFrameDriver,
  snapshot,
} from '@/test/fakes'
import { FrameScheduler } from '@/features/conversation/store/frameScheduler'

import { WorkspaceStore } from './workspaceStore'

function agent(
  id: string,
  parentId: string | null = null,
  archived = false,
): Agent {
  return {
    id,
    parentId,
    name: id,
    cwd: 'C:\\work',
    autoMode: false,
    providerId: 'provider',
    modelId: 'model',
    format: 'OpenAIChatCompletions',
    preset: 'Medium',
    networkParameter: {
      connectionTimeout: 30_000,
      streamingFirstTokenTimeout: 180_000,
      streamingSseTimeout: 30_000,
      nonStreamingResponseTimeout: 120_000,
    },
    networkErrorRetry: 0,
    serverErrorRetry: 0,
    malformedOutputRetry: 0,
    contextSize: 0,
    latestTps: 0,
    latestCacheHitRate: 0,
    cacheHeartbeatInterval: 0,
    cacheHeartbeatMinimalContext: 0,
    lastInferenceRequestTime: null,
    lastCacheHeartbeatTime: null,
    maxCacheHeartbeatTime: null,
    initialTools: [],
    actorRunning: false,
    archived,
    actorState: 'NoActor',
    error: null,
    createdAt: 0,
  }
}

interface WorkspaceHarness {
  readonly workspace: WorkspaceStore
  readonly serverConnector: FakeConnector<ServerEvent>
  readonly agentConnector: FakeConnector<AgentEvent>
  readonly timer: FakeTimer
  readonly listAgents: ReturnType<typeof vi.fn>
  readonly listProviders: ReturnType<typeof vi.fn>
  readonly listPresets: ReturnType<typeof vi.fn>
}

function harness(options: {
  agents?: Agent[]
  getSnapshot?: (agentId: string) => Promise<AgentSnapshot>
} = {}): WorkspaceHarness {
  const serverConnector = new FakeConnector<ServerEvent>()
  const agentConnector = new FakeConnector<AgentEvent>()
  const timer = new FakeTimer()
  const driver = new ManualFrameDriver()
  const scheduler = new FrameScheduler(driver)
  const listAgents = vi.fn(async () => options.agents ?? [])
  const listProviders = vi.fn(async (): Promise<Provider[]> => [])
  const listPresets = vi.fn(async (): Promise<AgentPreset[]> => [])
  const workspace = new WorkspaceStore({
    listAgents,
    listProviders,
    listPresets,
    getSnapshot:
      options.getSnapshot ?? (async () => snapshot()),
    getHistory: async () => [],
    connectServerEvents: (handlers) =>
      serverConnector.connect(handlers),
    connectAgentEvents: (_agentId, handlers) =>
      agentConnector.connect(handlers),
    scheduler,
    timer,
    now: () => driver.nowValue,
    idleDisposeMs: 250,
    conversationIdleDisposeMs: 250,
    reconnectDelayMs: () => 500,
  })
  return {
    workspace,
    serverConnector,
    agentConnector,
    timer,
    listAgents,
    listProviders,
    listPresets,
  }
}

async function waitFor(
  predicate: () => boolean,
  messageText = 'condition not reached',
): Promise<void> {
  for (let attempt = 0; attempt < 20; attempt += 1) {
    if (predicate()) {
      return
    }
    await flushMicrotasks()
  }
  throw new Error(messageText)
}

async function initialize(value: WorkspaceHarness): Promise<void> {
  const ready = value.workspace.initialize()
  expect(value.serverConnector.connections).toHaveLength(1)
  value.serverConnector.connections[0]?.resolveReady()
  await ready
  await flushMicrotasks()
}

describe('WorkspaceStore 初始化', () => {
  it('先订阅服务器事件流，再拉取列表，并合并初始化期间事件', async () => {
    const agentsPage = deferred<Agent[]>()
    const value = harness()
    value.listAgents.mockImplementationOnce(() => agentsPage.promise)

    const ready = value.workspace.initialize()
    expect(value.listAgents).not.toHaveBeenCalled()
    value.serverConnector.connections[0]?.resolveReady()
    await flushMicrotasks()

    expect(value.listAgents).toHaveBeenCalledTimes(1)
    value.serverConnector.connections[0]?.emit({
      AgentCreate: { agent: agent('created-during-init') },
    })
    agentsPage.resolve([agent('listed')])
    await ready
    await flushMicrotasks()

    const state = value.workspace.getSnapshot()
    expect(state.initStatus).toBe('ready')
    expect(state.serverConnection).toBe('connected')
    expect(state.agents.map((item) => item.id)).toEqual([
      'listed',
      'created-during-init',
    ])
  })

  it('StrictMode 式 retain/release/retain 只建立一条服务器事件流', () => {
    const value = harness()
    const { workspace, serverConnector, timer } = value

    workspace.retain()
    expect(serverConnector.connections).toHaveLength(1)
    workspace.release()
    expect(timer.pendingCount).toBe(1)

    workspace.retain()
    expect(timer.pendingCount).toBe(0)
    expect(serverConnector.connections).toHaveLength(1)

    workspace.release()
    timer.advance(250)
    expect(workspace.getSnapshot().serverConnection).toBe('offline')
  })
})

describe('WorkspaceStore Agent 事件', () => {
  it('创建、更新、删除事件同步 Agent 列表与打开的分屏', async () => {
    const value = harness({ agents: [agent('a')] })
    await initialize(value)
    const { workspace, serverConnector } = value

    workspace.openAgent('a')
    expect(workspace.getSnapshot().openAgentIds).toEqual(['a'])
    const conversation = workspace.getConversation('a')
    expect(conversation).toBeDefined()

    serverConnector.connections[0]?.emit({
      AgentUpdate: { agent: agent('a', null, true) },
    })
    expect(workspace.getSnapshot().agents[0]?.archived).toBe(true)

    serverConnector.connections[0]?.emit({
      AgentCreate: { agent: agent('b') },
    })
    expect(workspace.getSnapshot().agents.map((item) => item.id)).toEqual([
      'a',
      'b',
    ])

    serverConnector.connections[0]?.emit({
      AgentDelete: { agentId: 'a' },
    })
    expect(workspace.getSnapshot().agents.map((item) => item.id)).toEqual([
      'b',
    ])
    expect(workspace.getSnapshot().openAgentIds).toEqual([])
    expect(workspace.getConversation('a')).toBeUndefined()
    expect(conversation?.getSnapshot().connection).toBe('offline')
  })

  it('openAgent/closeAgent 管理引用计数并复用会话 store', () => {
    const value = harness({ agents: [agent('a')] })
    const { workspace, agentConnector, timer } = value

    const opened = workspace.openAgent('a')
    expect(workspace.openAgent('a')).toBe(opened)
    expect(agentConnector.connections).toHaveLength(1)

    workspace.closeAgent('a')
    expect(workspace.getSnapshot().openAgentIds).toEqual([])
    expect(timer.pendingCount).toBeGreaterThan(0)

    workspace.openAgent('a')
    expect(workspace.getConversation('a')).toBe(opened)
    expect(agentConnector.connections).toHaveLength(1)
  })
})

describe('WorkspaceStore 服务器重连', () => {
  it('断线后重新订阅并刷新列表', async () => {
    const value = harness({ agents: [agent('a')] })
    await initialize(value)
    const { workspace, serverConnector, timer } = value

    serverConnector.connections[0]?.fail('lagged')
    expect(workspace.getSnapshot().serverConnection).toBe('reconnecting')
    expect(timer.pendingCount).toBe(1)

    value.listAgents.mockResolvedValue([agent('a'), agent('b')])
    timer.advance(500)
    expect(serverConnector.connections).toHaveLength(2)
    serverConnector.connections[1]?.resolveReady()
    await waitFor(
      () => workspace.getSnapshot().serverConnection === 'connected',
    )

    expect(workspace.getSnapshot().agents.map((item) => item.id)).toEqual([
      'a',
      'b',
    ])
    expect(value.listAgents).toHaveBeenCalledTimes(2)
  })

  it('重连期间删除的 Agent 不会出现在刷新后的列表', async () => {
    const value = harness({ agents: [agent('a')] })
    await initialize(value)
    const { workspace, serverConnector, timer } = value

    serverConnector.connections[0]?.fail('lagged')
    const agentsPage = deferred<Agent[]>()
    value.listAgents.mockImplementationOnce(() => agentsPage.promise)
    timer.advance(500)
    serverConnector.connections[1]?.resolveReady()
    await flushMicrotasks()

    serverConnector.connections[1]?.emit({
      AgentDelete: { agentId: 'a' },
    })
    agentsPage.resolve([agent('a')])
    await waitFor(
      () => workspace.getSnapshot().serverConnection === 'connected',
    )

    expect(workspace.getSnapshot().agents).toEqual([])
  })
})

describe('WorkspaceStore 会话', () => {
  it('ensureConversation 不启动连接，retain 后才启动', async () => {
    const value = harness()
    const store = value.workspace.ensureConversation('agent')
    expect(value.agentConnector.connections).toHaveLength(0)

    store.retain()
    expect(value.agentConnector.connections).toHaveLength(1)
    value.agentConnector.connections[0]?.resolveReady()
    await store.ready

    const inbox: AgentEvent = {
      NewInbox: { inbox: message(1, 'User') },
    }
    value.agentConnector.connections[0]?.emit(inbox)
    // 实时代码事件会经过共享帧调度；这里只验证连接已建立和快照可读。
    expect(store.getSnapshot().agentId).toBe('agent')
  })
})
