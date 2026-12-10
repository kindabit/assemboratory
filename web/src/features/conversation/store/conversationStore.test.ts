import { describe, expect, it, vi } from 'vitest'

import type { AgentEvent, AgentSnapshot } from '@/types/contract'

import { ConversationStore } from './conversationStore'
import { FrameScheduler } from './frameScheduler'
import {
  deferred,
  FakeConnector,
  FakeTimer,
  flushMicrotasks,
  message,
  messages,
  ManualFrameDriver,
  snapshot,
} from '@/test/fakes'

interface Harness {
  readonly store: ConversationStore
  readonly connector: FakeConnector<AgentEvent>
  readonly timer: FakeTimer
  readonly driver: ManualFrameDriver
  readonly getSnapshot: ReturnType<typeof vi.fn>
  readonly getHistory: ReturnType<typeof vi.fn>
}

function harness(options: {
  getSnapshot?: (agentId: string) => Promise<AgentSnapshot>
  getHistory?: (agentId: string, before: number) => Promise<never[]>
} = {}): Harness {
  const connector = new FakeConnector<AgentEvent>()
  const timer = new FakeTimer()
  const driver = new ManualFrameDriver()
  const scheduler = new FrameScheduler(driver)
  const getSnapshot = vi.fn(
    options.getSnapshot ?? (async () => snapshot()),
  )
  const getHistory = vi.fn(
    options.getHistory ?? (async () => []),
  )
  const store = new ConversationStore('agent', {
    getSnapshot,
    getHistory,
    connectAgentEvents: (_agentId, handlers) =>
      connector.connect(handlers),
    scheduler,
    timer,
    now: () => driver.nowValue,
    idleDisposeMs: 250,
    reconnectDelayMs: () => 500,
  })
  return { store, connector, timer, driver, getSnapshot, getHistory }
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

async function boot(harnessValue: Harness): Promise<void> {
  harnessValue.store.start()
  const connection = harnessValue.connector.connections[0]
  expect(connection).toBeDefined()
  connection?.resolveReady()
  await harnessValue.store.ready
  await flushMicrotasks()
}

describe('ConversationStore 初始化与生命周期', () => {
  it('先等待订阅 ready，再请求快照，并合并初始化期间事件', async () => {
    const pending = deferred<AgentSnapshot>()
    const value = harness({
      getSnapshot: () => pending.promise,
    })
    const { store, connector } = value

    store.start()
    const connection = connector.connections[0]
    expect(connection).toBeDefined()
    expect(value.getSnapshot).not.toHaveBeenCalled()

    connection?.resolveReady()
    await flushMicrotasks()
    expect(value.getSnapshot).toHaveBeenCalledTimes(1)
    expect(store.getSnapshot().connection).toBe('connecting')

    const finalMessage = message(1, 'Output', 'hello')
    connection?.emit('InferenceStarted')
    connection?.emit({
      ModelDelta: { delta: { Output: { text: 'hello' } } },
    })
    connection?.emit({ MessageAppended: { message: finalMessage } })
    connection?.emit({ InferenceFinished: { isError: false } })

    pending.resolve(snapshot({ message: [finalMessage] }))
    await store.ready
    await flushMicrotasks()

    const state = store.getSnapshot()
    expect(state.connection).toBe('connected')
    expect(state.messages.map((item) => item.id)).toEqual([1])
    expect(state.live.output).toBe('')
    expect(state.live.active).toBe(false)
  })

  it('close 幂等并停止重连', async () => {
    const value = harness()
    await boot(value)
    const connection = value.connector.connections[0]

    value.store.close()
    value.store.close()

    expect(connection?.closeCalls).toBe(1)
    expect(value.store.getSnapshot().connection).toBe('offline')
    expect(value.timer.pendingCount).toBe(0)
  })

  it('StrictMode 式 retain/release/retain 不会建立第二条连接', () => {
    const value = harness()
    const { store, connector, timer } = value

    store.retain()
    expect(connector.connections).toHaveLength(1)
    store.release()
    expect(timer.pendingCount).toBe(1)

    store.retain()
    expect(timer.pendingCount).toBe(0)
    expect(connector.connections).toHaveLength(1)

    store.release()
    timer.advance(250)
    expect(store.getSnapshot().connection).toBe('offline')
  })

  it('断线后重新订阅并重新请求快照，旧连接事件被忽略', async () => {
    const value = harness()
    await boot(value)
    const first = value.connector.connections[0]

    first?.fail('lagged')
    expect(value.store.getSnapshot().connection).toBe('reconnecting')
    expect(value.store.getSnapshot().connectionError).toContain('lagged')
    expect(value.timer.pendingCount).toBe(1)

    first?.emit({ NewInbox: { inbox: message(9, 'User') } })

    value.timer.advance(500)
    expect(value.connector.connections).toHaveLength(2)
    value.connector.connections[1]?.resolveReady()
    await waitFor(
      () => value.store.getSnapshot().connection === 'connected',
    )

    expect(value.getSnapshot).toHaveBeenCalledTimes(2)
    expect(
      value.store
        .getSnapshot()
        .inbox.some((item) => item.id === 9),
    ).toBe(false)
  })

  it('过期快照响应不会覆盖新连接的快照', async () => {
    const firstSnapshot = deferred<AgentSnapshot>()
    const secondSnapshot = deferred<AgentSnapshot>()
    let calls = 0
    const value = harness({
      getSnapshot: () => {
        calls += 1
        return calls === 1
          ? firstSnapshot.promise
          : secondSnapshot.promise
      },
    })
    const { store, connector, timer } = value

    store.start()
    connector.connections[0]?.resolveReady()
    await flushMicrotasks()
    connector.connections[0]?.fail('decode error')
    timer.advance(500)
    connector.connections[1]?.resolveReady()
    await flushMicrotasks()

    secondSnapshot.resolve(snapshot({ message: [message(2)] }))
    await store.ready
    firstSnapshot.resolve(snapshot({ message: [message(1)] }))
    await flushMicrotasks()

    expect(store.getSnapshot().messages.map((item) => item.id)).toEqual([2])
  })
})

describe('ConversationStore 历史分页', () => {
  it('加载旧页并保持游标/分页状态', async () => {
    const value = harness({
      getSnapshot: async () =>
        snapshot({ message: messages({ from: 21, to: 40 }) }),
    })
    await boot(value)
    expect(value.store.getSnapshot().history.hasMore).toBe(true)
    expect(value.store.getSnapshot().history.oldestMessageId).toBe(21)

    const page = deferred<ReturnType<typeof messages>>()
    value.getHistory.mockImplementationOnce(() => page.promise)
    const request = value.store.loadOlderHistory()
    expect(value.store.getSnapshot().history.loading).toBe(true)

    page.resolve(messages({ from: 1, to: 20 }))
    await expect(request).resolves.toBe(true)
    expect(
      value.store.getSnapshot().messages.map((item) => item.id),
    ).toEqual(Array.from({ length: 40 }, (_, index) => index + 1))
    expect(value.store.getSnapshot().history.hasMore).toBe(true)
  })

  it('快照代次变化后丢弃在途历史响应', async () => {
    const value = harness({
      getSnapshot: async () =>
        snapshot({ message: messages({ from: 21, to: 40 }) }),
    })
    await boot(value)

    const page = deferred<ReturnType<typeof messages>>()
    value.getHistory.mockImplementationOnce(() => page.promise)
    const request = value.store.loadOlderHistory()

    // 模拟一次重连快照：代次递增，旧历史请求失效。
    value.connector.connections[0]?.fail('lagged')
    value.timer.advance(500)
    value.connector.connections[1]?.resolveReady()
    await waitFor(
      () => value.store.getSnapshot().connection === 'connected',
    )
    page.resolve(messages({ from: 1, to: 20 }))

    await expect(request).resolves.toBe(false)
    expect(
      value.store.getSnapshot().messages.map((item) => item.id),
    ).toEqual(
      messages({ from: 21, to: 40 }).map((item) => item.id),
    )
  })
})

describe('ConversationStore 流式 TPS', () => {
  it('帧内合并 delta 并发布 TPS，推理结束后清空', async () => {
    const value = harness()
    await boot(value)
    const connection = value.connector.connections[0]
    value.driver.nowValue = 0

    connection?.emit('InferenceStarted')
    connection?.emit({
      ModelDelta: { delta: { Output: { text: 'hello world' } } },
    })
    value.driver.run(0)

    const streaming = value.store.getSnapshot()
    expect(streaming.live.output).toBe('hello world')
    expect(streaming.tps).not.toBeNull()
    expect(streaming.tps ?? 0).toBeGreaterThan(0)

    connection?.emit({
      MessageAppended: {
        message: message(1, 'Output', 'hello world'),
      },
    })
    connection?.emit({ InferenceFinished: { isError: false } })
    value.driver.run(34)
    expect(value.store.getSnapshot().live.output).toBe('')
    expect(value.store.getSnapshot().tps).toBeNull()
  })
})
