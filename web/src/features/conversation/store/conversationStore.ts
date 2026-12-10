import type {
  AgentEvent,
  AgentSnapshot,
  Message,
} from '@/types/contract'
import type { SseConnection, SseHandlers } from '@/lib/sse'

import {
  applyConversationEvent,
  applyHistoryPage,
  applySnapshotToState,
  beginHistoryRequest,
  conversationMessageIds,
  createInitialConversationState,
  estimateDeltaTokens,
  failHistoryRequest,
  ThroughputWindow,
  updateConversationState,
} from '../model'
import type {
  ConversationState,
  ReceivedAgentEvent,
} from '../model'
import {
  FrameScheduler,
  sharedFrameScheduler,
} from './frameScheduler'
import type { TimerApi } from './timer'
import { defaultTimer, reconnectDelay } from './timer'

export interface ConversationApi {
  getSnapshot(agentId: string): Promise<AgentSnapshot>
  getHistory(agentId: string, beforeMessageId: number): Promise<Message[]>
}

export interface ConversationStoreDependencies extends ConversationApi {
  connectAgentEvents(
    agentId: string,
    handlers: SseHandlers<AgentEvent>,
  ): SseConnection<AgentEvent>
  scheduler?: FrameScheduler
  timer?: TimerApi
  now?: () => number
  /** 引用计数归零后延迟关闭的时间；用于 React StrictMode 的重复挂载。 */
  idleDisposeMs?: number
  /** 第 n 次重连的等待时间；默认 500ms 指数退避，上限 5s。 */
  reconnectDelayMs?: (attempt: number) => number
  initiallyFollowOutput?: boolean
}

type Phase = 'idle' | 'initializing' | 'live' | 'reconnecting' | 'closed'

let conversationSequence = 0

function describeError(error: unknown): string {
  if (error instanceof Error && error.message.length > 0) {
    return error.message
  }
  if (typeof error === 'string' && error.length > 0) {
    return error
  }
  return 'Agent 事件流连接失败'
}

/**
 * 单个 Agent 的会话外部状态。
 *
 * 生命周期严格遵循：订阅 → `ready`（读取循环已启动）→ 快照请求 →
 * 合并初始化期间缓存的事件。断线、lag 或解码错误会关闭旧订阅并重新
 * 执行同一流程；所有异步结果都带连接代次，过期结果不会写入状态。
 *
 * 该类不依赖 React 或 DOM；React 通过 `useSyncExternalStore` 订阅它。
 */
export class ConversationStore {
  readonly agentId: string
  readonly ready: Promise<void>

  private readonly deps: ConversationStoreDependencies
  private readonly scheduler: FrameScheduler
  private readonly timer: TimerApi
  private readonly now: () => number
  private readonly idleDisposeMs: number
  private readonly reconnectDelayFor: (attempt: number) => number
  private readonly frameKey: string
  private readonly listeners = new Set<() => void>()
  private readonly throughput = new ThroughputWindow()

  private state: ConversationState
  private connection: SseConnection<AgentEvent> | null = null
  private phase: Phase = 'idle'
  private generation = 0
  private reconnectAttempt = 0
  private reconnectHandle: number | null = null
  private disposeHandle: number | null = null
  private references = 0
  private started = false
  private closed = true
  private readyResolved = false
  private resolveReady: (() => void) | null = null
  private bootstrapEvents: ReceivedAgentEvent[] = []
  private bufferedEvents: ReceivedAgentEvent[] = []

  constructor(
    agentId: string,
    dependencies: ConversationStoreDependencies,
  ) {
    conversationSequence += 1
    this.agentId = agentId
    this.deps = dependencies
    this.scheduler = dependencies.scheduler ?? sharedFrameScheduler
    this.timer = dependencies.timer ?? defaultTimer
    this.now = dependencies.now ?? (() => this.scheduler.now())
    this.idleDisposeMs = dependencies.idleDisposeMs ?? 250
    this.reconnectDelayFor =
      dependencies.reconnectDelayMs ?? reconnectDelay
    this.frameKey = `conversation:${agentId}:${conversationSequence}`
    this.state = createInitialConversationState(agentId)
    if (dependencies.initiallyFollowOutput === false) {
      this.state = updateConversationState(this.state, {
        followOutput: false,
      })
    }

    this.ready = new Promise<void>((resolve) => {
      this.resolveReady = resolve
    })
  }

  /** 稳定的 `subscribe` 引用，可直接传给 `useSyncExternalStore`。 */
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  /** 稳定、不可变的当前快照。 */
  readonly getSnapshot = (): ConversationState => this.state

  /** 服务端渲染快照与客户端一致；该 store 不使用 DOM。 */
  readonly getServerSnapshot = (): ConversationState => this.state

  get isClosed(): boolean {
    return this.closed
  }

  get referenceCount(): number {
    return this.references
  }

  /** 显式启动；和 `retain()` 二选一即可。重复调用无副作用。 */
  start(): void {
    if (this.started) {
      return
    }
    this.closed = false
    this.started = true
    this.reconnectAttempt = 0
    this.patch({
      connection: 'connecting',
      connectionError: null,
      tps: null,
    })
    this.openConnection()
  }

  /** 组件挂载时引用 +1。归零后延迟关闭以兼容 StrictMode。 */
  retain(): this {
    this.references += 1
    this.cancelScheduledDispose()
    if (!this.started) {
      this.start()
    }
    return this
  }

  /** 组件卸载时引用 -1。 */
  release(): void {
    if (this.references > 0) {
      this.references -= 1
    }
    if (this.references === 0) {
      this.scheduleDispose()
    }
  }

  /** 立即关闭，幂等。关闭后仍可 `start()` 重新建立连接。 */
  close(): void {
    if (this.closed) {
      return
    }
    this.closed = true
    this.started = false
    this.references = 0
    this.phase = 'closed'
    this.generation += 1
    this.clearReconnectTimer()
    this.cancelScheduledDispose()
    this.connection?.close()
    this.connection = null
    this.bootstrapEvents = []
    this.bufferedEvents = []
    this.throughput.reset()
    this.scheduler.unschedule(this.frameKey)
    this.resolveReadyOnce()
    if (this.state.connection !== 'offline' || this.state.connectionError !== null) {
      this.patch({
        connection: 'offline',
        connectionError: null,
        tps: null,
      })
    }
  }

  /** `close()` 的别名，便于与工作区/调度器生命周期命名保持一致。 */
  dispose(): void {
    this.close()
  }

  /** 主动重新订阅并重新请求快照；用于 UI 的“立即重试”。 */
  reconnect(): void {
    if (this.closed) {
      this.start()
      return
    }
    this.generation += 1
    this.connection?.close()
    this.connection = null
    this.bootstrapEvents = []
    this.bufferedEvents = []
    this.throughput.reset()
    this.phase = 'reconnecting'
    this.patch({
      connection: 'reconnecting',
      connectionError: null,
      tps: null,
    })
    this.openConnection()
  }

  /**
   * 加载更早一页历史。快照代次或最早消息游标变化时返回 false 并丢弃结果。
   */
  async loadOlderHistory(): Promise<boolean> {
    const current = this.state
    const before = current.history.oldestMessageId
    if (
      current.history.loading ||
      !current.history.hasMore ||
      before === null
    ) {
      return false
    }
    const generation = current.history.generation
    this.commit(beginHistoryRequest(current))

    try {
      const page = await this.deps.getHistory(this.agentId, before)
      if (this.closed) {
        return false
      }
      const result = applyHistoryPage(
        this.state,
        generation,
        before,
        page,
      )
      if (result.accepted) {
        this.commit(result.state)
        return true
      }
      return false
    } catch (error) {
      if (this.closed) {
        return false
      }
      this.commit(
        failHistoryRequest(
          this.state,
          generation,
          describeError(error),
        ),
      )
      return false
    }
  }

  /** 用户滚动状态由 UI 写入；核心只保存，不操作 DOM。 */
  setFollowOutput(followOutput: boolean): void {
    if (this.state.followOutput === followOutput) {
      return
    }
    this.patch({ followOutput })
  }

  private openConnection(): void {
    if (this.closed) {
      return
    }

    const generation = this.generation + 1
    this.generation = generation
    this.phase = 'initializing'
    this.bootstrapEvents = []
    this.bufferedEvents = []
    this.throughput.reset()
    this.patch({
      connection:
        this.reconnectAttempt > 0 ? 'reconnecting' : 'connecting',
      connectionError: null,
      tps: null,
    })

    let connection: SseConnection<AgentEvent>
    try {
      connection = this.deps.connectAgentEvents(this.agentId, {
        onEvent: (event) => this.receive(generation, event),
        onError: (message) => this.handleFailure(generation, message),
      })
    } catch (error) {
      this.handleFailure(generation, describeError(error))
      return
    }

    this.connection = connection
    void connection.ready.then(
      () => {
        void this.bootstrap(generation)
      },
      (error: unknown) => {
        this.handleFailure(generation, describeError(error))
      },
    )
    void connection.done.then(
      () => {
        this.handleFailure(generation, 'Agent 事件流已结束')
      },
      (error: unknown) => {
        this.handleFailure(generation, describeError(error))
      },
    )
  }

  private async bootstrap(generation: number): Promise<void> {
    if (!this.isCurrent(generation)) {
      return
    }

    let snapshot: AgentSnapshot
    try {
      snapshot = await this.deps.getSnapshot(this.agentId)
    } catch (error) {
      this.handleFailure(generation, describeError(error))
      return
    }
    if (!this.isCurrent(generation)) {
      return
    }

    const snapshotMessageIds = conversationMessageIds(snapshot.message)
    const events = this.bootstrapEvents
    this.bootstrapEvents = []
    this.phase = 'live'

    let state = applySnapshotToState(this.state, snapshot)
    for (const item of events) {
      this.recordThroughput(item)
      state = applyConversationEvent(state, item.event, {
        snapshotMessageIds,
      })
    }
    state = updateConversationState(state, {
      connection: 'connected',
      connectionError: null,
      tps: state.live.active
        ? this.throughput.tps(this.now())
        : null,
    })

    this.reconnectAttempt = 0
    this.commit(state)
    this.resolveReadyOnce()
  }

  private receive(generation: number, event: AgentEvent): void {
    if (!this.isCurrent(generation)) {
      return
    }
    const item: ReceivedAgentEvent = {
      event,
      receivedAt: this.now(),
    }
    if (this.phase === 'initializing') {
      this.bootstrapEvents.push(item)
      return
    }
    this.bufferedEvents.push(item)
    this.scheduler.schedule(this.frameKey, this.flushFrame)
  }

  private readonly flushFrame = (): void => {
    const items = this.bufferedEvents
    if (items.length === 0) {
      return
    }
    this.bufferedEvents = []

    let state = this.state
    for (const item of items) {
      this.recordThroughput(item)
      state = applyConversationEvent(state, item.event)
    }
    state = this.withTps(state)
    this.commit(state)
  }

  private recordThroughput(item: ReceivedAgentEvent): void {
    const event = item.event
    if (typeof event === 'string') {
      if (event === 'InferenceStarted') {
        this.throughput.reset()
      }
      return
    }
    if ('InferenceFinished' in event) {
      this.throughput.reset()
      return
    }
    if ('ModelDelta' in event) {
      this.throughput.record(
        item.receivedAt,
        estimateDeltaTokens(event.ModelDelta.delta),
      )
    }
  }

  private withTps(state: ConversationState): ConversationState {
    const tps = state.live.active
      ? this.throughput.tps(this.now())
      : null
    if (tps === state.tps) {
      return state
    }
    return updateConversationState(state, { tps })
  }

  private handleFailure(generation: number, message: string): void {
    if (!this.isCurrent(generation) || this.closed) {
      return
    }
    // 使本次连接的在途快照与事件全部过期。
    this.generation += 1
    this.phase = 'reconnecting'
    this.connection?.close()
    this.connection = null
    this.bootstrapEvents = []
    this.bufferedEvents = []
    this.throughput.reset()
    this.patch({
      connection: 'reconnecting',
      connectionError: message,
      tps: null,
    })
    this.scheduleReconnect()
  }

  private scheduleReconnect(): void {
    if (this.reconnectHandle !== null) {
      return
    }
    const delay = this.reconnectDelayFor(this.reconnectAttempt)
    this.reconnectAttempt += 1
    this.reconnectHandle = this.timer.setTimeout(() => {
      this.reconnectHandle = null
      this.openConnection()
    }, delay)
  }

  private scheduleDispose(): void {
    if (this.disposeHandle !== null) {
      return
    }
    this.disposeHandle = this.timer.setTimeout(() => {
      this.disposeHandle = null
      this.close()
    }, this.idleDisposeMs)
  }

  private cancelScheduledDispose(): void {
    if (this.disposeHandle === null) {
      return
    }
    this.timer.clearTimeout(this.disposeHandle)
    this.disposeHandle = null
  }

  private clearReconnectTimer(): void {
    if (this.reconnectHandle === null) {
      return
    }
    this.timer.clearTimeout(this.reconnectHandle)
    this.reconnectHandle = null
  }

  private isCurrent(generation: number): boolean {
    return generation === this.generation
  }

  private resolveReadyOnce(): void {
    if (this.readyResolved) {
      return
    }
    this.readyResolved = true
    this.resolveReady?.()
    this.resolveReady = null
  }

  private patch(
    patch: Partial<Omit<ConversationState, 'revision'>>,
  ): void {
    this.commit(updateConversationState(this.state, patch))
  }

  private commit(state: ConversationState): void {
    if (state === this.state) {
      return
    }
    this.state = state
    for (const listener of this.listeners) {
      listener()
    }
  }
}
