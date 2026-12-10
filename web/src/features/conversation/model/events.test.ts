import { describe, expect, it } from 'vitest'

import type {
  AgentEvent,
  AsyncToolCallInfo,
  Message,
  PendingInteraction,
} from '@/types/contract'

import {
  applyBootstrapEvents,
  applyConversationEvent,
  applyHistoryPage,
  applySnapshotToState,
  conversationMessageIds,
  createInitialConversationState,
} from './index'
import type { ConversationState } from './types'
import { message, messages, snapshot } from '../store/__tests__/support'

function bootedState(values: Partial<Parameters<typeof snapshot>[0]> = {}): ConversationState {
  const state = createInitialConversationState('agent')
  return applySnapshotToState(state, snapshot(values))
}

function asyncTool(id: string): AsyncToolCallInfo {
  return {
    asyncToolExecutionId: id,
    toolExecutionId: `tool-${id}`,
    agentId: 'agent',
    callMessageId: 1,
    toolName: 'shell',
    toolParameter: '{}',
  }
}

function interaction(id: number): PendingInteraction {
  return {
    interactionId: id,
    interaction: {
      Approval: { message: `approve ${id}` },
    },
  }
}

describe('初始化事件合并', () => {
  it('快照已包含最终消息时丢弃初始化期间的临时 delta', () => {
    const finalMessage = message(1, 'Output', 'hello')
    const state = bootedState({ message: [finalMessage] })
    const events: AgentEvent[] = [
      'InferenceStarted',
      {
        ModelDelta: {
          delta: { Output: { text: 'hello' } },
        },
      },
      { MessageAppended: { message: finalMessage } },
      { InferenceFinished: { isError: false } },
    ]

    const merged = applyBootstrapEvents(
      state,
      events,
      conversationMessageIds(snapshot({ message: [finalMessage] }).message),
    )

    expect(merged.messages).toHaveLength(1)
    expect(merged.live.active).toBe(false)
    expect(merged.live.interrupted).toBe(false)
    expect(merged.live.output).toBe('')
    expect(merged.live.hasContent).toBe(false)
  })

  it('快照为空时最终消息正常落库且隐藏临时 delta', () => {
    const state = bootedState()
    const finalMessage = message(1, 'Output', 'hello')
    const merged = applyBootstrapEvents(
      state,
      [
        'InferenceStarted',
        {
          ModelDelta: {
            delta: { Output: { text: 'hello' } },
          },
        },
        { MessageAppended: { message: finalMessage } },
        { InferenceFinished: { isError: false } },
      ],
      conversationMessageIds([]),
    )

    expect(merged.messages.map((item) => item.id)).toEqual([1])
    expect(merged.live.active).toBe(false)
    expect(merged.live.output).toBe('')
  })

  it('推理异常中断且内容未落库时保留部分输出', () => {
    let state = bootedState()
    state = applyConversationEvent(state, 'InferenceStarted')
    state = applyConversationEvent(state, {
      ModelDelta: { delta: { Output: { text: 'partial' } } },
    })
    state = applyConversationEvent(state, {
      InferenceFinished: { isError: true },
    })

    expect(state.messages).toHaveLength(0)
    expect(state.live.interrupted).toBe(true)
    expect(state.live.output).toBe('partial')
    expect(state.live.error).toContain('异常')
    expect(state.tps).toBeNull()
  })
})

describe('inbox、异步工具与交互事件合并', () => {
  it('快照与事件按 ID 去重，并保持排序', () => {
    let state = bootedState({
      inbox: [message(1, 'User')],
      asyncToolCalls: [asyncTool('first')],
      interactions: [interaction(1)],
    })

    state = applyConversationEvent(state, {
      NewInbox: { inbox: message(1, 'User') },
    })
    state = applyConversationEvent(state, {
      NewInbox: { inbox: message(2, 'User') },
    })
    state = applyConversationEvent(state, {
      InboxRemoved: { inboxId: 1 },
    })
    state = applyConversationEvent(state, {
      AsyncToolExecStarted: { asyncToolInfo: asyncTool('first') },
    })
    state = applyConversationEvent(state, {
      AsyncToolExecStarted: { asyncToolInfo: asyncTool('second') },
    })
    state = applyConversationEvent(state, {
      AsyncToolExecFinished: { asyncToolExecutionId: 'first' },
    })
    state = applyConversationEvent(state, {
      NewInteraction: { interaction: interaction(1) },
    })
    state = applyConversationEvent(state, {
      NewInteraction: { interaction: interaction(3) },
    })
    state = applyConversationEvent(state, {
      InteractionResolved: { interactionId: 1 },
    })

    expect(state.inbox.map((item) => item.id)).toEqual([2])
    expect(
      state.asyncToolCalls.map((item) => item.asyncToolExecutionId),
    ).toEqual(['second'])
    expect(
      state.interactions.map((item) => item.interactionId),
    ).toEqual([3])
  })

  it('重复事件不改变 revision', () => {
    let state = bootedState({
      inbox: [message(1, 'User')],
    })
    const revision = state.revision
    state = applyConversationEvent(state, {
      NewInbox: { inbox: message(1, 'User') },
    })
    expect(state.revision).toBe(revision)
  })
})

describe('历史分页', () => {
  function prepare(): ConversationState {
    return bootedState({ message: messages({ from: 21, to: 40 }) })
  }

  it('只接受匹配快照代次与游标的历史页', () => {
    const state = prepare()
    const generation = state.history.generation
    const before = state.history.oldestMessageId
    expect(before).toBe(21)

    const accepted = applyHistoryPage(
      state,
      generation,
      before!,
      messages({ from: 1, to: 20 }),
    )
    expect(accepted.accepted).toBe(true)
    expect(accepted.state.messages.map((item) => item.id)).toEqual(
      Array.from({ length: 40 }, (_, index) => index + 1),
    )
    expect(accepted.state.history.loading).toBe(false)

    const duplicate = applyHistoryPage(
      accepted.state,
      generation,
      before!,
      messages({ from: 1, to: 20 }),
    )
    expect(duplicate.accepted).toBe(false)
    expect(duplicate.state.messages).toHaveLength(40)
  })

  it('重连快照递增代次后旧请求被拒绝', () => {
    const state = prepare()
    const generation = state.history.generation
    const before = state.history.oldestMessageId
    const refreshed = applySnapshotToState(
      state,
      snapshot({ message: messages({ from: 20, to: 40 }) }),
    )

    const stale = applyHistoryPage(
      refreshed,
      generation,
      before!,
      messages({ from: 1, to: 20 }),
    )
    expect(stale.accepted).toBe(false)
    expect(stale.state).toBe(refreshed)
  })

  it('重叠快照保留已加载旧页', () => {
    const state = prepare()
    const older = applyHistoryPage(
      state,
      state.history.generation,
      state.history.oldestMessageId!,
      messages({ from: 1, to: 20 }),
    ).state

    const refreshed = applySnapshotToState(
      older,
      snapshot({ message: messages({ from: 30, to: 46 }) }),
    )
    expect(refreshed.messages.map((item) => item.id)).toEqual(
      Array.from({ length: 46 }, (_, index) => index + 1),
    )
    expect(refreshed.history.hasMore).toBe(true)
  })
})

describe('消息版本', () => {
  it('只有消息内容变化时才递增 messageVersion', () => {
    const state = bootedState({ message: [message(1)] })
    const version = state.messageVersion
    const next = applyConversationEvent(state, {
      NewInbox: { inbox: message(9, 'User') },
    })
    expect(next.messageVersion).toBe(version)

    const appended = applyConversationEvent(state, {
      MessageAppended: { message: message(2) },
    })
    expect(appended.messageVersion).toBe(version + 1)
  })

  it('批量追加消息只产生一个升序列表', () => {
    let state = bootedState()
    const appended: Message[] = [
      message(3),
      message(1),
      message(2),
    ]
    for (const item of appended) {
      state = applyConversationEvent(state, {
        MessageAppended: { message: item },
      })
    }
    expect(state.messages.map((item) => item.id)).toEqual([1, 2, 3])
  })
})
