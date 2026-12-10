import type {
  AgentEvent,
  AsyncToolCallInfo,
  Message,
  ModelUsage,
  PendingInteraction,
} from '@/types/contract'

/** 历史分页大小；与服务端返回的一页消息数量约定一致。 */
export const HISTORY_PAGE_SIZE = 20

/**
 * 会话连接状态。
 *
 * - `idle`：尚未启动；
 * - `connecting`：首次订阅或首次快照中；
 * - `connected`：订阅已启动且快照已合并；
 * - `reconnecting`：断线、lag 或解码错误后重新订阅中；
 * - `offline`：被显式关闭。
 */
export type ConversationConnectionStatus =
  | 'idle'
  | 'connecting'
  | 'connected'
  | 'reconnecting'
  | 'offline'

/** 流式工具调用缓冲；按 provider 的 index 排序。 */
export interface LiveToolCall {
  readonly index: number
  readonly id: string
  readonly name: string
  readonly arguments: string
}

/** Cot/Output/工具调用的临时流式状态，不写入历史消息列表。 */
export interface LiveState {
  readonly active: boolean
  /** 推理结束后仍有未落库内容时置为 true。 */
  readonly interrupted: boolean
  readonly error: string | null
  readonly cot: string
  readonly output: string
  readonly toolCalls: readonly LiveToolCall[]
  readonly usage: ModelUsage | null
  readonly finishReason: string | null
  readonly hasContent: boolean
  /** 本次推理的最终消息已经落库；用于结束时丢弃临时 delta。 */
  readonly persistedInRun: boolean
  /** 初始化合并时发现快照已包含本次推理的最终消息。 */
  readonly completedInSnapshot: boolean
}

export interface HistoryState {
  readonly loading: boolean
  readonly hasMore: boolean
  /**
   * 快照代次。每次成功应用快照都会递增；历史响应必须同时匹配
   * 代次与请求时的最早消息游标才会被接受。
   */
  readonly generation: number
  readonly oldestMessageId: number | null
  readonly error: string | null
}

/**
 * 一个 Agent 会话的不可变快照。
 *
 * 每次发布都会创建一个新对象，但未变化的数组/字符串保留原引用，
 * 因此 `useSyncExternalStore` 的 selector 可以按消息版本、流式状态
 * 或连接状态分别订阅，而不必在每次 token 上重渲染整棵组件树。
 */
export interface ConversationState {
  readonly agentId: string
  readonly revision: number
  readonly messageVersion: number
  readonly messages: readonly Message[]
  readonly inbox: readonly Message[]
  readonly asyncToolCalls: readonly AsyncToolCallInfo[]
  readonly interactions: readonly PendingInteraction[]
  readonly live: LiveState
  readonly tps: number | null
  readonly connection: ConversationConnectionStatus
  readonly connectionError: string | null
  readonly history: HistoryState
  /** 由 UI 写入；核心不直接操作 DOM 或滚动容器。 */
  readonly followOutput: boolean
}

/** 已带接收时间的 SSE 事件；用于在帧内计算 TPS。 */
export interface ReceivedAgentEvent {
  readonly event: AgentEvent
  readonly receivedAt: number
}

export interface ApplyEventOptions {
  /**
   * 初始化合并时由快照提供的消息 ID 集合。命中时不再追加该消息，
   * 并把它视为本次推理已经落库的最终消息。
   */
  readonly snapshotMessageIds?: ReadonlySet<number>
}

export function createInitialLiveState(): LiveState {
  return {
    active: false,
    interrupted: false,
    error: null,
    cot: '',
    output: '',
    toolCalls: [],
    usage: null,
    finishReason: null,
    hasContent: false,
    persistedInRun: false,
    completedInSnapshot: false,
  }
}

export function createInitialHistoryState(): HistoryState {
  return {
    loading: false,
    hasMore: false,
    generation: 0,
    oldestMessageId: null,
    error: null,
  }
}

export function createInitialConversationState(
  agentId: string,
): ConversationState {
  return {
    agentId,
    revision: 0,
    messageVersion: 0,
    messages: [],
    inbox: [],
    asyncToolCalls: [],
    interactions: [],
    live: createInitialLiveState(),
    tps: null,
    connection: 'idle',
    connectionError: null,
    history: createInitialHistoryState(),
    followOutput: true,
  }
}
