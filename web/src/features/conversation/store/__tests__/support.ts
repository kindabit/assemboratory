import { vi } from 'vitest'

import type {
  AgentEvent,
  AgentSnapshot,
  Message,
  MessageType,
  ServerEvent,
} from '@/types/contract'
import type { SseConnection, SseHandlers } from '@/lib/sse'

import type { FrameDriver } from '../frameScheduler'
import type { TimerApi } from '../timer'

export interface Deferred<T> {
  readonly promise: Promise<T>
  resolve(value: T): void
  reject(error: unknown): void
}

export function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void
  let reject!: (error: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

export async function flushMicrotasks(): Promise<void> {
  await Promise.resolve()
  await Promise.resolve()
  await Promise.resolve()
}

export class FakeTimer implements TimerApi {
  private nextHandle = 1
  private now = 0
  private readonly tasks = new Map<
    number,
    { at: number; callback: () => void }
  >()

  setTimeout(callback: () => void, milliseconds: number): number {
    const handle = this.nextHandle
    this.nextHandle += 1
    this.tasks.set(handle, {
      at: this.now + milliseconds,
      callback,
    })
    return handle
  }

  clearTimeout(handle: number): void {
    this.tasks.delete(handle)
  }

  get pendingCount(): number {
    return this.tasks.size
  }

  advance(milliseconds: number): void {
    const target = this.now + milliseconds
    while (true) {
      let nextHandle: number | null = null
      let nextAt = Number.POSITIVE_INFINITY
      for (const [handle, task] of this.tasks) {
        if (task.at <= target && task.at < nextAt) {
          nextAt = task.at
          nextHandle = handle
        }
      }
      if (nextHandle === null) {
        break
      }
      const task = this.tasks.get(nextHandle)
      this.tasks.delete(nextHandle)
      if (task !== undefined) {
        this.now = task.at
        task.callback()
      }
    }
    this.now = target
  }
}

export class ManualFrameDriver implements FrameDriver {
  private nextHandle = 1
  private readonly frames = new Map<
    number,
    (timestamp: number) => void
  >()

  nowValue = 0

  requestFrame(callback: (timestamp: number) => void): number {
    const handle = this.nextHandle
    this.nextHandle += 1
    this.frames.set(handle, callback)
    return handle
  }

  cancelFrame(handle: number): void {
    this.frames.delete(handle)
  }

  now(): number {
    return this.nowValue
  }

  get pendingFrames(): number {
    return this.frames.size
  }

  run(timestamp: number): void {
    const callbacks = [...this.frames.values()]
    this.frames.clear()
    for (const callback of callbacks) {
      callback(timestamp)
    }
  }
}

export interface FakeConnection<T> extends SseConnection<T> {
  readonly handlers: SseHandlers<T>
  closeCalls: number
  closed: boolean
  resolveReady(): void
  rejectReady(error: unknown): void
  emit(event: T): void
  fail(message: string): void
  finish(): void
}

export class FakeConnector<T> {
  readonly connections: FakeConnection<T>[] = []

  readonly connect = (handlers: SseHandlers<T>): FakeConnection<T> => {
    const ready = deferred<void>()
    const done = deferred<void>()
    let closed = false
    let closeCalls = 0

    const connection: FakeConnection<T> = {
      handlers,
      ready: ready.promise,
      done: done.promise,
      closeCalls,
      closed: false,
      close: () => {
        connection.closeCalls += 1
        if (closed) {
          return
        }
        closed = true
        connection.closed = true
        done.resolve()
      },
      resolveReady: () => {
        ready.resolve()
      },
      rejectReady: (error) => {
        ready.reject(error)
      },
      emit: (event) => {
        handlers.onEvent(event)
      },
      fail: (message) => {
        handlers.onError?.(message)
        if (!closed) {
          closed = true
          connection.closed = true
          done.resolve()
        }
      },
      finish: () => {
        if (!closed) {
          closed = true
          connection.closed = true
          done.resolve()
        }
      },
    }
    this.connections.push(connection)
    return connection
  }
}

export type FakeAgentConnector = FakeConnector<AgentEvent>
export type FakeServerConnector = FakeConnector<ServerEvent>

export function message(
  id: number,
  messageType: MessageType = 'Output',
  text = `message-${id}`,
): Message {
  return {
    id,
    agentId: 'agent',
    cutIn: false,
    messageType,
    text,
    toolCallId: null,
    toolName: null,
    toolArguments: null,
    asyncToolExecutionId: null,
    createdAt: id,
    medias: [],
  }
}

export function messages(
  range: { from: number; to: number },
  type: MessageType = 'Output',
): Message[] {
  const result: Message[] = []
  for (let id = range.from; id <= range.to; id += 1) {
    result.push(message(id, type))
  }
  return result
}

export function snapshot(
  values: Partial<AgentSnapshot> = {},
): AgentSnapshot {
  return {
    message: [],
    inbox: [],
    asyncToolCalls: [],
    interactions: [],
    ...values,
  }
}

export function spySnapshot(
  value: AgentSnapshot,
): (agentId: string) => Promise<AgentSnapshot> {
  return vi.fn(async () => value)
}
