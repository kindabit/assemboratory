/**
 * SSE 基础层。
 *
 * - 使用 POST + `fetch` + `ReadableStream` 读取事件流；
 * - `SseDecoder` 支持任意字节分块、多行 `data`、注释、CRLF 与 16 MiB 上限；
 * - `connectAgentEvents` / `connectServerEvents` 返回稳定的订阅句柄：
 *   `ready` 在响应成功且读取循环启动后 resolve，调用方应在 `ready` 之后请求快照；
 *   `done` 在正常关闭、传输错误或解码错误后 resolve，错误通过 `onError` 报告；
 *   `close` 幂等，并通过内部 `AbortController` 取消请求。
 */

import { ApiError, apiErrorFromResponse, apiUrl } from './api'
import type { AgentEvent, ServerEvent } from '../types/contract'
import { ContractError, parseAgentEvent, parseServerEvent } from '../types/contract'

/** 单个 SSE 事件允许缓冲的最大字节数。 */
export const MAX_SSE_EVENT_BYTES = 16 * 1024 * 1024

export interface SseFrame {
  event?: string
  data: string
}

export interface SseConnection<T> {
  /** 仅用于保留事件类型参数，运行时不存在。 */
  readonly eventType?: T
  /** fetch 响应成功且读取循环已启动后 resolve；HTTP/网络错误时 reject。 */
  ready: Promise<void>
  /** 正常关闭、传输错误或解码错误后 resolve。 */
  done: Promise<void>
  /** 幂等取消订阅。 */
  close(): void
}

export interface SseHandlers<T> {
  onEvent(event: T): void
  onError?(message: string): void
}

export interface SseConnectionOptions {
  fetchImpl?: typeof fetch
  /** 便于测试的上限覆盖；默认 {@link MAX_SSE_EVENT_BYTES}。 */
  maxEventBytes?: number
  /** 外部取消信号；触发时等价于调用 `close()`。 */
  signal?: AbortSignal
}

interface SseDecoderOptions {
  maxEventBytes?: number
}

type ByteArray = Uint8Array<ArrayBufferLike>

function concatBytes(left: ByteArray, right: ByteArray): ByteArray {
  if (left.length === 0) {
    return right.slice()
  }
  if (right.length === 0) {
    return left
  }
  const merged = new Uint8Array(left.length + right.length)
  merged.set(left, 0)
  merged.set(right, left.length)
  return merged
}

/**
 * 增量 SSE 解码器。
 *
 * 每次 `push` 返回本次已完整结束的事件帧；未以空行结束的帧可以调用 `finish()`
 * 在流关闭时补发。UTF-8 多字节字符可以跨网络分块。
 */
export class SseDecoder {
  private buffer: ByteArray = new Uint8Array(0)
  private event: string | undefined
  private dataLines: string[] = []
  private dataBytes = 0
  private readonly maxEventBytes: number
  private readonly textDecoder = new TextDecoder('utf-8', { fatal: true })

  constructor(options: SseDecoderOptions = {}) {
    const max = options.maxEventBytes ?? MAX_SSE_EVENT_BYTES
    if (!Number.isFinite(max) || max <= 0) {
      throw new RangeError('maxEventBytes 必须是正数')
    }
    this.maxEventBytes = max
  }

  push(chunk: ByteArray): SseFrame[] {
    this.buffer = concatBytes(this.buffer, chunk)
    if (this.buffer.length > this.maxEventBytes) {
      throw this.overflow()
    }

    const frames: SseFrame[] = []
    let consumed = 0
    for (let index = 0; index < this.buffer.length; index += 1) {
      if (this.buffer[index] !== 0x0a) {
        continue
      }
      let lineEnd = index
      if (lineEnd > consumed && this.buffer[lineEnd - 1] === 0x0d) {
        lineEnd -= 1
      }
      const line = this.decodeLine(this.buffer.subarray(consumed, lineEnd))
      consumed = index + 1
      const frame = this.pushLine(line)
      if (frame !== undefined) {
        frames.push(frame)
      }
    }
    if (consumed > 0) {
      this.buffer = this.buffer.slice(consumed)
    }
    return frames
  }

  /** 流结束时补发最后一个未以空行结束的帧。 */
  finish(): SseFrame[] {
    const frames: SseFrame[] = []
    if (this.buffer.length > 0) {
      let end = this.buffer.length
      if (this.buffer[end - 1] === 0x0d) {
        end -= 1
      }
      const line = this.decodeLine(this.buffer.subarray(0, end))
      this.buffer = new Uint8Array(0)
      const frame = this.pushLine(line)
      if (frame !== undefined) {
        frames.push(frame)
      }
    }
    const frame = this.takeFrame()
    this.event = undefined
    if (frame !== undefined) {
      frames.push(frame)
    }
    return frames
  }

  private decodeLine(bytes: ByteArray): string {
    try {
      return this.textDecoder.decode(bytes)
    } catch {
      throw new ApiError('SSE 包含无效 UTF-8')
    }
  }

  private pushLine(line: string): SseFrame | undefined {
    if (line.length === 0) {
      const frame = this.takeFrame()
      this.event = undefined
      return frame
    }
    if (line.startsWith(':')) {
      return undefined
    }

    const separator = line.indexOf(':')
    const field = separator === -1 ? line : line.slice(0, separator)
    let value = separator === -1 ? '' : line.slice(separator + 1)
    if (value.startsWith(' ')) {
      value = value.slice(1)
    }

    switch (field) {
      case 'event':
        this.event = value
        break
      case 'data':
        this.dataLines.push(value)
        this.dataBytes += new TextEncoder().encode(value).length + 1
        if (this.dataBytes > this.maxEventBytes) {
          throw this.overflow()
        }
        break
      default:
        break
    }
    return undefined
  }

  private takeFrame(): SseFrame | undefined {
    if (this.dataLines.length === 0) {
      return undefined
    }
    const frame: SseFrame = {
      event: this.event,
      data: this.dataLines.join('\n'),
    }
    this.dataLines = []
    this.dataBytes = 0
    this.event = undefined
    return frame
  }

  private overflow(): ApiError {
    return new ApiError('单个 SSE 事件超过 16 MiB，已停止接收')
  }
}

function errorFromFrame(data: string): ApiError {
  try {
    const parsed: unknown = JSON.parse(data)
    if (
      parsed !== null &&
      typeof parsed === 'object' &&
      typeof (parsed as { error?: unknown }).error === 'string' &&
      (parsed as { error: string }).error.length > 0
    ) {
      return new ApiError((parsed as { error: string }).error)
    }
  } catch {
    // 不是 JSON：直接使用原始文本作为错误消息。
  }
  return new ApiError(data.length > 0 ? data : 'SSE 事件流返回错误')
}

function describeError(error: unknown): ApiError {
  if (error instanceof ApiError) {
    return error
  }
  if (error instanceof ContractError) {
    return new ApiError(error.message)
  }
  if (error instanceof Error && error.message.length > 0) {
    return new ApiError(error.message)
  }
  return new ApiError('SSE 连接失败或事件流已中断')
}

function isAbortError(error: unknown): boolean {
  return (
    (error instanceof DOMException && error.name === 'AbortError') ||
    (error instanceof Error && error.name === 'AbortError')
  )
}

function createConnection<T>(
  path: string,
  body: unknown,
  parse: (raw: unknown) => T,
  handlers: SseHandlers<T>,
  options: SseConnectionOptions,
): SseConnection<T> {
  const controller = new AbortController()
  let closed = false
  let readySettled = false

  let resolveReady!: () => void
  let rejectReady!: (error: unknown) => void
  const ready = new Promise<void>((resolve, reject) => {
    resolveReady = resolve
    rejectReady = reject
  })
  // 调用方可能只关心 done；避免未消费的 ready rejection 成为未处理拒绝。
  void ready.catch(() => undefined)

  const settleReady = (): void => {
    if (!readySettled) {
      readySettled = true
      resolveReady()
    }
  }

  const failReady = (error: unknown): void => {
    if (!readySettled) {
      readySettled = true
      rejectReady(error)
    }
  }

  const close = (): void => {
    if (closed) {
      return
    }
    closed = true
    controller.abort()
  }

  const externalSignal = options.signal
  const onExternalAbort = (): void => close()
  if (externalSignal !== undefined) {
    if (externalSignal.aborted) {
      close()
    } else {
      externalSignal.addEventListener('abort', onExternalAbort, { once: true })
    }
  }

  const done = (async () => {
    const fetchImpl = options.fetchImpl ?? fetch
    try {
      const headers = new Headers({ Accept: 'text/event-stream' })
      const init: RequestInit = {
        method: 'POST',
        headers,
        signal: controller.signal,
      }
      if (body !== undefined) {
        headers.set('Content-Type', 'application/json')
        init.body = JSON.stringify(body)
      }

      const response = await fetchImpl(apiUrl(path), init)
      if (!response.ok) {
        throw await apiErrorFromResponse(response)
      }
      if (response.body === null) {
        throw new ApiError('浏览器未提供 SSE ReadableStream')
      }

      const decoder = new SseDecoder({ maxEventBytes: options.maxEventBytes })
      const reader = response.body.getReader()
      // 先建立读取循环，再让外部请求快照，避免丢失订阅与快照之间的事件。
      settleReady()

      while (!controller.signal.aborted) {
        const { done: finished, value } = await reader.read()
        if (finished) {
          break
        }
        if (value !== undefined) {
          for (const frame of decoder.push(value)) {
            dispatchFrame(frame)
          }
        }
      }
      if (!controller.signal.aborted) {
        for (const frame of decoder.finish()) {
          dispatchFrame(frame)
        }
      }
      reader.releaseLock()
    } catch (error) {
      if (controller.signal.aborted || isAbortError(error)) {
        settleReady()
        return
      }
      const apiError = describeError(error)
      failReady(apiError)
      handlers.onError?.(apiError.message)
    } finally {
      if (externalSignal !== undefined) {
        externalSignal.removeEventListener('abort', onExternalAbort)
      }
    }

    function dispatchFrame(frame: SseFrame): void {
      if (frame.event === 'error') {
        throw errorFromFrame(frame.data)
      }
      let value: unknown
      try {
        value = JSON.parse(frame.data)
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error)
        throw new ApiError(`无法解析 SSE 事件：${message}`)
      }
      handlers.onEvent(parse(value))
    }
  })()

  return { ready, done, close }
}

/** 监听单个 Agent 的事件流。 */
export function connectAgentEvents(
  agentId: string,
  handlers: SseHandlers<AgentEvent>,
  options: SseConnectionOptions = {},
): SseConnection<AgentEvent> {
  return createConnection(
    '/agent/listen-agent-event',
    { agent_id: agentId },
    parseAgentEvent,
    handlers,
    options,
  )
}

/** 监听服务器级 Agent 列表事件流。 */
export function connectServerEvents(
  handlers: SseHandlers<ServerEvent>,
  options: SseConnectionOptions = {},
): SseConnection<ServerEvent> {
  return createConnection(
    '/server/listen-server-event',
    undefined,
    parseServerEvent,
    handlers,
    options,
  )
}

/**
 * 把任意 `ReadableStream<Uint8Array>` 解码为 SSE 帧。
 * 主要供测试或自定义传输层使用。
 */
export async function* decodeSseFrames(
  stream: ReadableStream<Uint8Array>,
  options: SseDecoderOptions = {},
): AsyncGenerator<SseFrame, void, void> {
  const reader = stream.getReader()
  const decoder = new SseDecoder(options)
  try {
    while (true) {
      const { done, value } = await reader.read()
      if (done) {
        break
      }
      if (value !== undefined) {
        yield* decoder.push(value)
      }
    }
    yield* decoder.finish()
  } finally {
    reader.releaseLock()
  }
}
