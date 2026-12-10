import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  MAX_SSE_EVENT_BYTES,
  SseDecoder,
  connectAgentEvents,
  connectServerEvents,
} from './sse'
import type { SseFrame } from './sse'
import type { AgentEvent, ServerEvent } from '../types/contract'

const encoder = new TextEncoder()

function bytes(text: string): Uint8Array {
  return encoder.encode(text)
}

function streamFromChunks(chunks: readonly Uint8Array[]): ReadableStream<Uint8Array> {
  let index = 0
  return new ReadableStream<Uint8Array>({
    pull(controller) {
      const chunk = chunks[index]
      if (chunk === undefined) {
        controller.close()
        return
      }
      index += 1
      controller.enqueue(chunk)
    },
  })
}

function frameStream(text: string): ReadableStream<Uint8Array> {
  return streamFromChunks([bytes(text)])
}

function decodeAll(text: string, chunkSize = 1): SseFrame[] {
  const input = bytes(text)
  const decoder = new SseDecoder()
  const frames: SseFrame[] = []
  for (let offset = 0; offset < input.length; offset += chunkSize) {
    frames.push(...decoder.push(input.subarray(offset, offset + chunkSize)))
  }
  frames.push(...decoder.finish())
  return frames
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('SseDecoder', () => {
  it('支持逐字节分块、CRLF、多帧与跨块 UTF-8', () => {
    const input = [
      ': keep-alive\r\n\r\n',
      'data:{"text":"你好，world 🦀"}\r\n\r\n',
      'event: error\n',
      'data:{"error":"lagged"}\n\n',
    ].join('')

    const frames = decodeAll(input)

    expect(frames).toHaveLength(2)
    expect(frames[0]?.event).toBeUndefined()
    expect(frames[0]?.data).toBe('{"text":"你好，world 🦀"}')
    expect(frames[1]?.event).toBe('error')
    expect(frames[1]?.data).toBe('{"error":"lagged"}')
  })

  it('合并多行 data 并忽略注释和未知字段', () => {
    const decoder = new SseDecoder()
    expect(decoder.push(bytes(': comment\ndata: first\n'))).toEqual([])
    expect(decoder.push(bytes('id: 42\nretry: 1000\ndata: second\n'))).toEqual([])

    const frames = decoder.push(bytes('data: third\n\ndata: next\n\n'))

    expect(frames).toHaveLength(2)
    expect(frames[0]?.data).toBe('first\nsecond\nthird')
    expect(frames[0]?.event).toBeUndefined()
    expect(frames[1]?.data).toBe('next')
  })

  it('支持 SSE 规范中冒号后的一个可选空格', () => {
    const frames = decodeAll('event:error\ndata:{"error":"x"}\n\n')
    expect(frames[0]?.event).toBe('error')
    expect(frames[0]?.data).toBe('{"error":"x"}')
  })

  it('流关闭时补发未以空行结束的帧', () => {
    const decoder = new SseDecoder()
    expect(decoder.push(bytes('event: done\n'))).toEqual([])
    expect(decoder.push(bytes('data: tail'))).toEqual([])
    expect(decoder.finish()).toEqual([{ event: 'done', data: 'tail' }])
  })

  it('默认上限是 16 MiB', () => {
    expect(MAX_SSE_EVENT_BYTES).toBe(16 * 1024 * 1024)
  })

  it('超过大小上限时抛出错误', () => {
    const decoder = new SseDecoder({ maxEventBytes: 32 })
    expect(() => decoder.push(bytes('data: 123456789012345678901234567890123'))).toThrow(
      /16 MiB/,
    )
  })

  it('多行 data 累计超过上限时同样停止', () => {
    const decoder = new SseDecoder({ maxEventBytes: 16 })
    decoder.push(bytes('data: 12345678\n'))
    expect(() => decoder.push(bytes('data: 12345678\n'))).toThrow(/16 MiB/)
  })
})

describe('connectServerEvents', () => {
  it('解析多帧并以 camelCase 交付事件', async () => {
    const events: ServerEvent[] = []
    const connection = connectServerEvents(
      { onEvent: (event) => events.push(event) },
      {
        fetchImpl: async () =>
          new Response(
            frameStream(
              'data:{"AgentDelete":{"agent_id":"agent-1"}}\n\n' +
                'data:{"AgentDelete":{"agent_id":"agent-2"}}\n\n',
            ),
            { status: 200 },
          ),
      },
    )

    await connection.ready
    await connection.done

    expect(events).toEqual([
      { AgentDelete: { agentId: 'agent-1' } },
      { AgentDelete: { agentId: 'agent-2' } },
    ])
  })

  it('event:error 通过 onError 报告并结束连接', async () => {
    const events: ServerEvent[] = []
    const errors: string[] = []
    const connection = connectServerEvents(
      {
        onEvent: (event) => events.push(event),
        onError: (message) => errors.push(message),
      },
      {
        fetchImpl: async () =>
          new Response(
            frameStream('event: error\ndata:{"error":"lagged"}\n\n'),
            { status: 200 },
          ),
      },
    )

    await connection.ready
    await connection.done

    expect(events).toEqual([])
    expect(errors).toEqual(['lagged'])
  })

  it('无法解析的事件通过 onError 报告', async () => {
    const errors: string[] = []
    const connection = connectServerEvents(
      {
        onEvent: () => undefined,
        onError: (message) => errors.push(message),
      },
      {
        fetchImpl: async () =>
          new Response(frameStream('data: not-json\n\n'), { status: 200 }),
      },
    )

    await connection.ready
    await connection.done

    expect(errors).toHaveLength(1)
    expect(errors[0]).toMatch(/无法解析 SSE 事件/)
  })

  it('HTTP 错误使 ready reject，并同时报告 onError', async () => {
    const errors: string[] = []
    const connection = connectServerEvents(
      {
        onEvent: () => undefined,
        onError: (message) => errors.push(message),
      },
      {
        fetchImpl: async () =>
          new Response(JSON.stringify({ error: 'nope' }), { status: 400 }),
      },
    )

    await expect(connection.ready).rejects.toThrow('nope')
    await connection.done

    expect(errors).toEqual(['HTTP 400：nope'])
  })

  it('close 幂等、取消底层 fetch 且 done 正常 settle', async () => {
    let streamController!: ReadableStreamDefaultController<Uint8Array>
    const stream = new ReadableStream<Uint8Array>({
      start(controller) {
        streamController = controller
      },
    })
    let signal: AbortSignal | null | undefined
    const errors: string[] = []

    const connection = connectServerEvents(
      {
        onEvent: () => undefined,
        onError: (message) => errors.push(message),
      },
      {
        fetchImpl: async (_input, init) => {
          signal = init?.signal
          signal?.addEventListener(
            'abort',
            () => {
              streamController.error(new DOMException('Aborted', 'AbortError'))
            },
            { once: true },
          )
          return new Response(stream, { status: 200 })
        },
      },
    )

    await connection.ready
    connection.close()
    connection.close()
    await connection.done

    expect(signal?.aborted).toBe(true)
    expect(errors).toEqual([])
  })
})

describe('connectAgentEvents', () => {
  it('解析嵌套 ModelDelta 与交互事件', async () => {
    const events: AgentEvent[] = []
    const body = [
      'data:{"ModelDelta":{"delta":{"Output":{"text":"hello"}}}}\n\n',
      'data:{"NewInteraction":{"interaction":{"interaction_id":7,"interaction":{"Approval":{"message":"run"}}}}}\n\n',
      'data:"FinalOutput"\n\n',
    ].join('')

    const connection = connectAgentEvents(
      'agent-1',
      { onEvent: (event) => events.push(event) },
      {
        fetchImpl: async (input, init) => {
          expect(String(input)).toMatch(/\/agent\/listen-agent-event$/)
          expect(init?.body).toBe(JSON.stringify({ agent_id: 'agent-1' }))
          return new Response(frameStream(body), { status: 200 })
        },
      },
    )

    await connection.ready
    await connection.done

    expect(events).toEqual([
      { ModelDelta: { delta: { Output: { text: 'hello' } } } },
      {
        NewInteraction: {
          interaction: {
            interactionId: 7,
            interaction: { Approval: { message: 'run' } },
          },
        },
      },
      'FinalOutput',
    ])
  })
})
