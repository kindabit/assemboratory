import type { ReactElement } from 'react'
import { render, type RenderResult } from '@testing-library/react'

import type { WorkspaceStoreDependencies } from '@/app/store'
import { ToastProvider } from '@/app/toast/ToastProvider'
import { WorkspaceProvider } from '@/app/workspace/WorkspaceProvider'
import type { Agent, AgentEvent, AgentPreset, Provider, ServerEvent } from '@/types/contract'

import { FakeConnector } from './fakes'

export function makeAgent(overrides: Partial<Agent> = {}): Agent {
  return {
    id: 'agent-1',
    parentId: null,
    name: 'Agent',
    cwd: 'C:\\work',
    autoMode: false,
    providerId: 'provider',
    modelId: 'model',
    format: 'OpenAIChatCompletions',
    preset: 'Off',
    networkParameter: {
      connectionTimeout: 0,
      streamingFirstTokenTimeout: 0,
      streamingSseTimeout: 0,
      nonStreamingResponseTimeout: 0,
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
    archived: false,
    actorState: 'NoActor',
    error: null,
    createdAt: 0,
    ...overrides,
  }
}

export function makePreset(overrides: Partial<AgentPreset> = {}): AgentPreset {
  return {
    name: '通用',
    description: '默认预设',
    providerId: 'provider',
    modelId: 'model',
    format: 'OpenAIChatCompletions',
    preset: 'Off',
    networkParameter: {
      connectionTimeout: 0,
      streamingFirstTokenTimeout: 0,
      streamingSseTimeout: 0,
      nonStreamingResponseTimeout: 0,
    },
    networkErrorRetry: 0,
    serverErrorRetry: 0,
    malformedOutputRetry: 0,
    cacheHeartbeatInterval: 0,
    cacheHeartbeatMinimalContext: 0,
    ...overrides,
  }
}

export interface FakeWorkspaceOptions {
  agents?: Agent[]
  presets?: AgentPreset[]
  providers?: Provider[]
}

export interface FakeWorkspace {
  dependencies: WorkspaceStoreDependencies
  /** 服务器事件流的假连接；调用 `connections[0].resolveReady()` 完成初始化。 */
  serverEvents: FakeConnector<ServerEvent>
}

export function createFakeWorkspace(options: FakeWorkspaceOptions = {}): FakeWorkspace {
  const serverEvents = new FakeConnector<ServerEvent>()
  const agentEvents = new FakeConnector<AgentEvent>()
  return {
    serverEvents,
    dependencies: {
      listProviders: async () => options.providers ?? [],
      listPresets: async () => options.presets ?? [],
      listAgents: async () => options.agents ?? [],
      getSnapshot: async () => ({ message: [], inbox: [], asyncToolCalls: [], interactions: [] }),
      getHistory: async () => [],
      connectServerEvents: serverEvents.connect,
      connectAgentEvents: (_agentId, handlers) => agentEvents.connect(handlers),
    },
  }
}

/** 在 Toast 与工作区 Provider 内渲染移动端页面；工作区依赖由测试通过 `vi.mock('@/app/store')` 注入。 */
export function renderMobilePage(ui: ReactElement): RenderResult {
  return render(
    <ToastProvider>
      <WorkspaceProvider>{ui}</WorkspaceProvider>
    </ToastProvider>,
  )
}
