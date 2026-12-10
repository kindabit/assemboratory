import type {
  AgentEvent,
  AgentSnapshot,
  AsyncToolCallInfo,
  Message,
  ModelDelta,
  PendingInteraction,
} from '@/types/contract'

import {
  appendMessage,
  isHistoryRequestCurrent,
  mergeHistoryPage,
  mergeSnapshotMessages,
  normalizeMessages,
} from './messages'
import {
  createInitialLiveState,
  HISTORY_PAGE_SIZE,
} from './types'
import type {
  ApplyEventOptions,
  ConversationState,
  HistoryState,
  LiveState,
  LiveToolCall,
} from './types'

export function conversationMessageIds(
  messages: readonly Message[],
): ReadonlySet<number> {
  return new Set(messages.map((message) => message.id))
}

function advance(
  state: ConversationState,
  patch: Partial<Omit<ConversationState, 'revision'>>,
): ConversationState {
  return { ...state, ...patch, revision: state.revision + 1 }
}

function replaceMessages(
  state: ConversationState,
  messages: readonly Message[],
): ConversationState {
  if (messages === state.messages) {
    return state
  }
  return advance(state, {
    messages,
    messageVersion: state.messageVersion + 1,
    history: {
      ...state.history,
      oldestMessageId: messages[0]?.id ?? null,
    },
  })
}

function appendInbox(
  inbox: readonly Message[],
  message: Message,
): readonly Message[] {
  return appendMessage(inbox, message)
}

function appendAsyncToolCall(
  calls: readonly AsyncToolCallInfo[],
  info: AsyncToolCallInfo,
): readonly AsyncToolCallInfo[] {
  if (
    calls.some(
      (call) => call.asyncToolExecutionId === info.asyncToolExecutionId,
    )
  ) {
    return calls
  }
  return [...calls, info]
}

function removeAsyncToolCall(
  calls: readonly AsyncToolCallInfo[],
  asyncToolExecutionId: string,
): readonly AsyncToolCallInfo[] {
  const next = calls.filter(
    (call) => call.asyncToolExecutionId !== asyncToolExecutionId,
  )
  return next.length === calls.length ? calls : next
}

function appendInteraction(
  interactions: readonly PendingInteraction[],
  interaction: PendingInteraction,
): readonly PendingInteraction[] {
  if (
    interactions.some(
      (item) => item.interactionId === interaction.interactionId,
    )
  ) {
    return interactions
  }
  const next = [...interactions, interaction]
  next.sort((left, right) => left.interactionId - right.interactionId)
  return next
}

function removeInteraction(
  interactions: readonly PendingInteraction[],
  interactionId: number,
): readonly PendingInteraction[] {
  const next = interactions.filter(
    (item) => item.interactionId !== interactionId,
  )
  return next.length === interactions.length ? interactions : next
}

function applyToolDelta(
  toolCalls: readonly LiveToolCall[],
  index: number,
  field: 'id' | 'name' | 'arguments',
  text: string,
): readonly LiveToolCall[] {
  const position = toolCalls.findIndex((tool) => tool.index === index)
  if (position === -1) {
    const created: LiveToolCall = {
      index,
      id: '',
      name: '',
      arguments: '',
      [field]: text,
    }
    return [...toolCalls, created].sort((left, right) => left.index - right.index)
  }

  const current = toolCalls[position]
  if (current === undefined) {
    return toolCalls
  }
  const next = [...toolCalls]
  next[position] = { ...current, [field]: current[field] + text }
  return next
}

function applyModelDelta(live: LiveState, delta: ModelDelta): LiveState {
  const base: LiveState = live.active
    ? live
    : {
        ...createInitialLiveState(),
        active: true,
      }

  if ('Cot' in delta) {
    const text = delta.Cot.text
    return {
      ...base,
      cot: base.cot + text,
      hasContent: base.hasContent || text.length > 0,
    }
  }
  if ('Output' in delta) {
    const text = delta.Output.text
    return {
      ...base,
      output: base.output + text,
      hasContent: base.hasContent || text.length > 0,
    }
  }
  if ('ToolCallId' in delta) {
    return {
      ...base,
      toolCalls: applyToolDelta(
        base.toolCalls,
        delta.ToolCallId.index,
        'id',
        delta.ToolCallId.text,
      ),
      hasContent: base.hasContent || delta.ToolCallId.text.length > 0,
    }
  }
  if ('ToolCallName' in delta) {
    return {
      ...base,
      toolCalls: applyToolDelta(
        base.toolCalls,
        delta.ToolCallName.index,
        'name',
        delta.ToolCallName.text,
      ),
      hasContent: base.hasContent || delta.ToolCallName.text.length > 0,
    }
  }
  if ('ToolCallArguments' in delta) {
    return {
      ...base,
      toolCalls: applyToolDelta(
        base.toolCalls,
        delta.ToolCallArguments.index,
        'arguments',
        delta.ToolCallArguments.text,
      ),
      hasContent:
        base.hasContent || delta.ToolCallArguments.text.length > 0,
    }
  }
  if ('Usage' in delta) {
    return { ...base, usage: delta.Usage }
  }
  return { ...base, finishReason: delta.Finish }
}

function isModelMessage(message: Message): boolean {
  return (
    message.messageType === 'Cot' ||
    message.messageType === 'Output' ||
    message.messageType === 'ToolCall'
  )
}

/**
 * 应用一个实时/初始化事件。
 *
 * 初始化时传入 `snapshotMessageIds`：快照已经包含的最终消息不再追加，
 * 同时标记该次推理已落库，结束时丢弃临时 delta，避免重复显示。
 */
export function applyConversationEvent(
  state: ConversationState,
  event: AgentEvent,
  options: ApplyEventOptions = {},
): ConversationState {
  if (event === 'InferenceStarted') {
    return advance(state, {
      live: { ...createInitialLiveState(), active: true },
      tps: null,
    })
  }
  if (event === 'FinalOutput') {
    return state
  }

  if ('NewInbox' in event) {
    const inbox = appendInbox(state.inbox, event.NewInbox.inbox)
    return inbox === state.inbox ? state : advance(state, { inbox })
  }
  if ('InboxRemoved' in event) {
    const inbox = state.inbox.filter(
      (message) => message.id !== event.InboxRemoved.inboxId,
    )
    return inbox.length === state.inbox.length ? state : advance(state, { inbox })
  }
  if ('MessageAppended' in event) {
    const message = event.MessageAppended.message
    const inSnapshot =
      options.snapshotMessageIds?.has(message.id) === true
    let next = state

    if (!inSnapshot) {
      const messages = appendMessage(state.messages, message)
      if (messages !== state.messages) {
        next = replaceMessages(state, messages)
      }
    }

    if (next.live.active && isModelMessage(message)) {
      next = advance(next, {
        live: {
          ...next.live,
          completedInSnapshot:
            next.live.completedInSnapshot || inSnapshot,
          persistedInRun: next.live.persistedInRun || !inSnapshot,
        },
      })
    }
    return next
  }
  if ('ModelDelta' in event) {
    return advance(state, {
      live: applyModelDelta(state.live, event.ModelDelta.delta),
    })
  }
  if ('InferenceFinished' in event) {
    const live = state.live
    const shouldHide =
      live.persistedInRun || live.completedInSnapshot || !live.hasContent
    const nextLive = shouldHide
      ? createInitialLiveState()
      : {
          ...live,
          active: false,
          interrupted: true,
          error: event.InferenceFinished.isError
            ? '模型推理异常结束'
            : null,
        }
    return advance(state, { live: nextLive, tps: null })
  }
  if ('AsyncToolExecStarted' in event) {
    const asyncToolCalls = appendAsyncToolCall(
      state.asyncToolCalls,
      event.AsyncToolExecStarted.asyncToolInfo,
    )
    return asyncToolCalls === state.asyncToolCalls
      ? state
      : advance(state, { asyncToolCalls })
  }
  if ('AsyncToolExecFinished' in event) {
    const asyncToolCalls = removeAsyncToolCall(
      state.asyncToolCalls,
      event.AsyncToolExecFinished.asyncToolExecutionId,
    )
    return asyncToolCalls === state.asyncToolCalls
      ? state
      : advance(state, { asyncToolCalls })
  }
  if ('NewInteraction' in event) {
    const interactions = appendInteraction(
      state.interactions,
      event.NewInteraction.interaction,
    )
    return interactions === state.interactions
      ? state
      : advance(state, { interactions })
  }
  if ('InteractionResolved' in event) {
    const interactions = removeInteraction(
      state.interactions,
      event.InteractionResolved.interactionId,
    )
    return interactions === state.interactions
      ? state
      : advance(state, { interactions })
  }
  return state
}

/**
 * 合并初始化期间缓存的事件。快照消息 ID 用于丢弃已落库的最终消息，
 * 其余事件保持到达顺序。
 */
export function applyBootstrapEvents(
  state: ConversationState,
  events: readonly AgentEvent[],
  snapshotMessageIds: ReadonlySet<number>,
): ConversationState {
  let next = state
  for (const event of events) {
    next = applyConversationEvent(next, event, {
      snapshotMessageIds,
    })
  }
  return next
}

export function applySnapshotToState(
  state: ConversationState,
  snapshot: AgentSnapshot,
): ConversationState {
  const merged = mergeSnapshotMessages(
    state.messages,
    state.history.hasMore,
    snapshot.message,
  )
  const inbox = normalizeMessages(snapshot.inbox)
  const interactions = [...snapshot.interactions]
  interactions.sort(
    (left, right) => left.interactionId - right.interactionId,
  )
  const messagesChanged = merged.messages !== state.messages

  return {
    ...state,
    revision: state.revision + 1,
    messages: merged.messages,
    messageVersion: state.messageVersion + (messagesChanged ? 1 : 0),
    inbox,
    asyncToolCalls: snapshot.asyncToolCalls,
    interactions,
    live: createInitialLiveState(),
    tps: null,
    history: {
      loading: false,
      hasMore: merged.hasMore,
      generation: state.history.generation + 1,
      oldestMessageId: merged.messages[0]?.id ?? null,
      error: null,
    },
  }
}

export interface HistoryPageResult {
  readonly state: ConversationState
  readonly accepted: boolean
}

/**
 * 插入历史页。只有快照代次与最早消息游标都对得上时才接受，
 * 这样重连快照或前一次分页之后的响应不会污染当前列表。
 */
export function applyHistoryPage(
  state: ConversationState,
  expectedGeneration: number,
  before: number,
  history: readonly Message[],
): HistoryPageResult {
  if (
    !isHistoryRequestCurrent(
      expectedGeneration,
      state.history.generation,
      before,
      state.history.oldestMessageId,
    )
  ) {
    return { state, accepted: false }
  }

  const messages = mergeHistoryPage(state.messages, history)
  const historyState: HistoryState = {
    ...state.history,
    loading: false,
    hasMore: history.length >= HISTORY_PAGE_SIZE,
    oldestMessageId: messages[0]?.id ?? null,
    error: null,
  }
  const messagesChanged = messages !== state.messages
  return {
    state: {
      ...state,
      revision: state.revision + 1,
      messages,
      messageVersion:
        state.messageVersion + (messagesChanged ? 1 : 0),
      history: historyState,
    },
    accepted: true,
  }
}

export function beginHistoryRequest(
  state: ConversationState,
): ConversationState {
  if (state.history.loading) {
    return state
  }
  return advance(state, {
    history: {
      ...state.history,
      loading: true,
      error: null,
    },
  })
}

export function failHistoryRequest(
  state: ConversationState,
  expectedGeneration: number,
  message: string,
): ConversationState {
  if (
    state.history.generation !== expectedGeneration ||
    !state.history.loading
  ) {
    return state
  }
  return advance(state, {
    history: {
      ...state.history,
      loading: false,
      error: message,
    },
  })
}

/** 通用 patch；用于连接状态、TPS、滚动跟随等 store 级字段。 */
export function updateConversationState(
  state: ConversationState,
  patch: Partial<Omit<ConversationState, 'revision'>>,
): ConversationState {
  return { ...state, ...patch, revision: state.revision + 1 }
}
