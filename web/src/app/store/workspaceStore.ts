import type {
  Agent,
  AgentEvent,
  AgentPreset,
  Provider,
  ServerEvent,
} from '@/types/contract'
import type { SseConnection, SseHandlers } from '@/lib/sse'

import {
  removeAgent as removeAgentFromList,
  upsertAgent as upsertAgentInList,
} from '@/features/agents/model'
import { ConversationStore } from '@/features/conversation/store/conversationStore'
import type { ConversationApi } from '@/features/conversation/store/conversationStore'
import type { FrameScheduler } from '@/features/conversation/store/frameScheduler'
import { sharedFrameScheduler } from '@/features/conversation/store/frameScheduler'
import type { TimerApi } from '@/features/conversation/store/timer'
import { defaultTimer, reconnectDelay } from '@/features/conversation/store/timer'

export type WorkspaceInitStatus = 'idle' | 'initializing' | 'ready' | 'error'

export type WorkspaceConnectionStatus =
  | 'idle'
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'offline'

export interface WorkspaceState {
  readonly revision: number
  readonly providers: readonly Provider[]
  readonly presets: readonly AgentPreset[]
  readonly agents: readonly Agent[]
  readonly openAgentIds: readonly string[]
  readonly serverConnection: WorkspaceConnectionStatus
  readonly initStatus: WorkspaceInitStatus
  readonly error: string | null
}

export interface WorkspaceApi {
  listProviders(): Promise<Provider[]>
  listPresets(): Promise<AgentPreset[]>
  listAgents(): Promise<Agent[]>
}

export interface WorkspaceStoreDependencies extends WorkspaceApi, ConversationApi {
  connectServerEvents(
    handlers: SseHandlers<ServerEvent>,
  ): SseConnection<ServerEvent>
  connectAgentEvents(
    agentId: string,
    handlers: SseHandlers<AgentEvent>,
  ): SseConnection<AgentEvent>
  scheduler?: FrameScheduler
  timer?: TimerApi
  now?: () => number
  /** 工作区引用归零后的延迟销毁时间；兼容 StrictMode。 */
  idleDisposeMs?: number
  /** 单个 Agent 会话引用归零后的延迟关闭时间。 */
  conversationIdleDisposeMs?: number
  reconnectDelayMs?: (attempt: number) => number
}

type ServerPhase = 'idle' | 'syncing' | 'live'

function describeError(error: unknown): string {
  if (error instanceof Error && error.message.length > 0) {
    return error.message
  }
  if (typeof error === 'string' && error.length > 0) {
    return error
  }
  return '服务器事件流连接失败'
}

function createInitialState(): WorkspaceState {
  return {
    revision: 0,
    providers: [],
    presets: [],
    agents: [],
    openAgentIds: [],
    serverConnection: 'idle',
    initStatus: 'idle',
    error: null,
  }
}

/**
 * 工作区/应用级外部状态。
 *
 * 管理 providers、presets、Agent 列表、打开的分屏、服务器事件流与初始化
 * 状态，并按需创建/释放每个 Agent 的 `ConversationStore`。服务器事件流
 * 同样遵循“订阅 → ready → 拉取列表 → 合并初始化期间事件”的顺序，断线
 * 后自动重新订阅并刷新列表。
 */
export class WorkspaceStore {
  private readonly deps: WorkspaceStoreDependencies
  private readonly scheduler: FrameScheduler
  private readonly timer: TimerApi
  private readonly now: () => number
  private readonly idleDisposeMs: number
  private readonly reconnectDelayFor: (attempt: number) => number
  private readonly listeners = new Set<() => void>()
  private readonly conversations = new Map<string, ConversationStore>()

  private state: WorkspaceState = createInitialState()
  private serverConnection: SseConnection<ServerEvent> | null = null
  private serverGeneration = 0
  private serverPhase: ServerPhase = 'idle'
  private serverReconnectAttempt = 0
  private serverReconnectHandle: number | null = null
  private serverBootstrapEvents: ServerEvent[] = []
  private initPromise: Promise<void> | null = null
  private references = 0
  private disposeHandle: number | null = null
  private disposed = true
  private loadedOnce = false

  constructor(dependencies: WorkspaceStoreDependencies) {
    this.deps = dependencies
    this.scheduler = dependencies.scheduler ?? sharedFrameScheduler
    this.timer = dependencies.timer ?? defaultTimer
    this.now = dependencies.now ?? (() => this.scheduler.now())
    this.idleDisposeMs = dependencies.idleDisposeMs ?? 250
    this.reconnectDelayFor =
      dependencies.reconnectDelayMs ?? reconnectDelay
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  readonly getSnapshot = (): WorkspaceState => this.state

  readonly getServerSnapshot = (): WorkspaceState => this.state

  get isDisposed(): boolean {
    return this.disposed
  }

  get referenceCount(): number {
    return this.references
  }

  /** 初始化服务器订阅并拉取 providers/presets/agents；重复调用复用同一 Promise。 */
  initialize(): Promise<void> {
    if (this.initPromise !== null) {
      return this.initPromise
    }
    this.cancelScheduledDispose()
    this.disposed = false
    this.patch({
      initStatus: 'initializing',
      serverConnection: 'connecting',
      error: null,
    })
    this.initPromise = this.startServer()
    return this.initPromise
  }

  /** 组件树挂载时引用 +1。归零后延迟销毁以兼容 StrictMode。 */
  retain(): this {
    this.references += 1
    this.cancelScheduledDispose()
    void this.initialize()
    return this
  }

  release(): void {
    if (this.references > 0) {
      this.references -= 1
    }
    if (this.references === 0) {
      this.scheduleDispose()
    }
  }

  /** 立即销毁服务器订阅和全部会话；幂等。 */
  dispose(): void {
    if (this.disposed) {
      return
    }
    this.disposed = true
    this.references = 0
    this.initPromise = null
    this.loadedOnce = false
    this.serverReconnectAttempt = 0
    this.serverGeneration += 1
    this.serverPhase = 'idle'
    this.serverBootstrapEvents = []
    this.clearServerReconnectTimer()
    this.cancelScheduledDispose()
    this.serverConnection?.close()
    this.serverConnection = null
    for (const conversation of this.conversations.values()) {
      conversation.close()
    }
    this.conversations.clear()
    this.commit({
      ...createInitialState(),
      revision: this.state.revision + 1,
      serverConnection: 'offline',
    })
  }

  /** 打开 Agent 分屏；幂等。返回其会话 store。 */
  openAgent(agentId: string): ConversationStore {
    const store = this.ensureConversation(agentId)
    if (!this.state.openAgentIds.includes(agentId)) {
      store.retain()
      this.patch({
        openAgentIds: [...this.state.openAgentIds, agentId],
      })
    }
    return store
  }

  /** 关闭 Agent 分屏；会话 store 延迟关闭，可被再次打开复用。 */
  closeAgent(agentId: string): void {
    if (!this.state.openAgentIds.includes(agentId)) {
      return
    }
    this.conversations.get(agentId)?.release()
    this.patch({
      openAgentIds: this.state.openAgentIds.filter(
        (id) => id !== agentId,
      ),
    })
  }

  toggleAgent(agentId: string): void {
    if (this.state.openAgentIds.includes(agentId)) {
      this.closeAgent(agentId)
    } else {
      this.openAgent(agentId)
    }
  }

  /** 获取或创建会话 store，但不增加引用、不启动连接。 */
  ensureConversation(agentId: string): ConversationStore {
    const existing = this.conversations.get(agentId)
    if (existing !== undefined) {
      return existing
    }
    const store = new ConversationStore(agentId, {
      getSnapshot: (id) => this.deps.getSnapshot(id),
      getHistory: (id, before) => this.deps.getHistory(id, before),
      connectAgentEvents: (id, handlers) =>
        this.deps.connectAgentEvents(id, handlers),
      scheduler: this.scheduler,
      timer: this.timer,
      now: this.now,
      idleDisposeMs:
        this.deps.conversationIdleDisposeMs ?? 250,
      reconnectDelayMs: this.reconnectDelayFor,
    })
    this.conversations.set(agentId, store)
    return store
  }

  /** 供 React 生命周期 hook 使用：确保存在并 retain。 */
  acquireConversation(agentId: string): ConversationStore {
    return this.ensureConversation(agentId).retain()
  }

  releaseConversation(agentId: string): void {
    this.conversations.get(agentId)?.release()
  }

  getConversation(agentId: string): ConversationStore | undefined {
    return this.conversations.get(agentId)
  }

  /** Agent 创建/更新事件；相同 ID 原位替换，新 Agent 追加。 */
  upsertAgent(agent: Agent): void {
    this.patch({
      agents: upsertAgentInList(this.state.agents, agent),
    })
  }

  setProviders(providers: readonly Provider[]): void {
    this.patch({ providers })
  }

  setPresets(presets: readonly AgentPreset[]): void {
    this.patch({ presets })
  }

  /** Agent 删除事件；同时关闭并移除其会话。 */
  removeAgent(agentId: string): void {
    const conversation = this.conversations.get(agentId)
    if (conversation !== undefined) {
      conversation.close()
      this.conversations.delete(agentId)
    }
    const agents = removeAgentFromList(this.state.agents, agentId)
    const openAgentIds = this.state.openAgentIds.filter(
      (id) => id !== agentId,
    )
    if (
      agents === this.state.agents &&
      openAgentIds.length === this.state.openAgentIds.length
    ) {
      return
    }
    this.patch({ agents, openAgentIds })
  }

  private async startServer(): Promise<void> {
    if (this.disposed) {
      return
    }
    const generation = this.serverGeneration + 1
    this.serverGeneration = generation
    this.serverPhase = 'syncing'
    this.serverBootstrapEvents = []
    this.patch({
      serverConnection:
        this.serverReconnectAttempt > 0 ? 'reconnecting' : 'connecting',
      error: null,
    })

    let connection: SseConnection<ServerEvent>
    try {
      connection = this.deps.connectServerEvents({
        onEvent: (event) => this.receiveServerEvent(generation, event),
        onError: (message) =>
          this.handleServerFailure(generation, message),
      })
    } catch (error) {
      this.handleServerFailure(generation, describeError(error))
      return
    }

    this.serverConnection = connection
    void connection.done.then(
      () => {
        this.handleServerFailure(generation, '服务器事件流已结束')
      },
      (error: unknown) => {
        this.handleServerFailure(generation, describeError(error))
      },
    )

    try {
      await connection.ready
    } catch (error) {
      this.handleServerFailure(generation, describeError(error))
      return
    }
    if (!this.isCurrentServer(generation)) {
      return
    }

    try {
      const [providers, presets, agents] = await Promise.all([
        this.deps.listProviders(),
        this.deps.listPresets(),
        this.deps.listAgents(),
      ])
      if (!this.isCurrentServer(generation)) {
        return
      }

      let nextAgents: readonly Agent[] = agents
      const deleted = new Set<string>()
      for (const event of this.serverBootstrapEvents) {
        if ('AgentCreate' in event) {
          nextAgents = upsertAgentInList(
            nextAgents,
            event.AgentCreate.agent,
          )
        } else if ('AgentUpdate' in event) {
          nextAgents = upsertAgentInList(
            nextAgents,
            event.AgentUpdate.agent,
          )
        } else {
          deleted.add(event.AgentDelete.agentId)
          nextAgents = removeAgentFromList(
            nextAgents,
            event.AgentDelete.agentId,
          )
        }
      }
      this.serverBootstrapEvents = []

      for (const agentId of deleted) {
        const conversation = this.conversations.get(agentId)
        conversation?.close()
        this.conversations.delete(agentId)
      }

      this.serverPhase = 'live'
      this.serverReconnectAttempt = 0
      this.loadedOnce = true
      this.commit({
        ...this.state,
        revision: this.state.revision + 1,
        providers,
        presets,
        agents: nextAgents,
        openAgentIds: this.state.openAgentIds.filter(
          (id) => !deleted.has(id),
        ),
        serverConnection: 'connected',
        initStatus: 'ready',
        error: null,
      })
    } catch (error) {
      this.handleServerFailure(generation, describeError(error))
    }
  }

  private receiveServerEvent(
    generation: number,
    event: ServerEvent,
  ): void {
    if (!this.isCurrentServer(generation)) {
      return
    }
    if (this.serverPhase === 'syncing') {
      this.serverBootstrapEvents.push(event)
      return
    }
    this.applyServerEvent(event)
  }

  private applyServerEvent(event: ServerEvent): void {
    if ('AgentCreate' in event) {
      this.upsertAgent(event.AgentCreate.agent)
      return
    }
    if ('AgentUpdate' in event) {
      this.upsertAgent(event.AgentUpdate.agent)
      return
    }
    this.removeAgent(event.AgentDelete.agentId)
  }

  private handleServerFailure(
    generation: number,
    message: string,
  ): void {
    if (!this.isCurrentServer(generation) || this.disposed) {
      return
    }
    this.serverGeneration += 1
    this.serverPhase = 'idle'
    this.serverConnection?.close()
    this.serverConnection = null
    this.serverBootstrapEvents = []
    this.patch({
      serverConnection: 'reconnecting',
      initStatus: this.loadedOnce ? this.state.initStatus : 'error',
      error: message,
    })
    this.scheduleServerReconnect()
  }

  private scheduleServerReconnect(): void {
    if (this.serverReconnectHandle !== null) {
      return
    }
    const delay = this.reconnectDelayFor(this.serverReconnectAttempt)
    this.serverReconnectAttempt += 1
    this.serverReconnectHandle = this.timer.setTimeout(() => {
      this.serverReconnectHandle = null
      void this.startServer()
    }, delay)
  }

  private isCurrentServer(generation: number): boolean {
    return (
      !this.disposed && generation === this.serverGeneration
    )
  }

  private scheduleDispose(): void {
    if (this.disposeHandle !== null) {
      return
    }
    this.disposeHandle = this.timer.setTimeout(() => {
      this.disposeHandle = null
      this.dispose()
    }, this.idleDisposeMs)
  }

  private cancelScheduledDispose(): void {
    if (this.disposeHandle === null) {
      return
    }
    this.timer.clearTimeout(this.disposeHandle)
    this.disposeHandle = null
  }

  private clearServerReconnectTimer(): void {
    if (this.serverReconnectHandle === null) {
      return
    }
    this.timer.clearTimeout(this.serverReconnectHandle)
    this.serverReconnectHandle = null
  }

  private patch(
    patch: Partial<Omit<WorkspaceState, 'revision'>>,
  ): void {
    this.commit({
      ...this.state,
      ...patch,
      revision: this.state.revision + 1,
    })
  }

  private commit(state: WorkspaceState): void {
    this.state = state
    for (const listener of this.listeners) {
      listener()
    }
  }
}
