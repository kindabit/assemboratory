import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  ApiError,
  API_PREFIX,
  apiUrl,
  blobUrl,
  interactionResultToWire,
  listDirectory,
  messageAgent,
  readServerFile,
  resolveToolInteraction,
  writeServerFile,
} from './api'
import type { PendingAttachmentPayload } from './api'

function mockFetch(
  handler: (
    input: RequestInfo | URL,
    init?: RequestInit,
  ) => Promise<Response>,
): ReturnType<typeof vi.fn> {
  const mock = vi.fn(handler)
  vi.stubGlobal('fetch', mock)
  return mock
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('apiUrl / blobUrl', () => {
  it('开发环境使用 /api 前缀', () => {
    expect(API_PREFIX).toBe(import.meta.env.DEV ? '/api' : '')
    expect(apiUrl('/agent/list-agents')).toBe(
      `${import.meta.env.DEV ? '/api' : ''}/agent/list-agents`,
    )
  })

  it('媒体 URL 编码 media id 并区分预览', () => {
    expect(blobUrl('a/b c')).toBe(
      `${API_PREFIX}/blob/get-media/a%2Fb%20c`,
    )
    expect(blobUrl('a/b c', true)).toBe(
      `${API_PREFIX}/blob/get-preview/a%2Fb%20c`,
    )
  })
})

describe('只读请求', () => {
  it('发送 JSON 请求体并把响应归一化为 camelCase', async () => {
    const fetchMock = mockFetch(async () =>
      new Response(
        JSON.stringify({
          current_path: 'C:\\',
          parent_path: null,
          can_go_up: true,
          directories: [],
          files: [{ name: 'readme.txt', path: 'C:\\readme.txt' }],
        }),
        { status: 200 },
      ),
    )

    const listing = await listDirectory('C:\\')

    expect(listing.canGoUp).toBe(true)
    expect(listing.files[0]?.name).toBe('readme.txt')

    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`${API_PREFIX}/server/list-directory`)
    expect(init.method).toBe('POST')
    expect(new Headers(init.headers).get('content-type')).toBe(
      'application/json',
    )
    expect(JSON.parse(String(init.body))).toEqual({ path: 'C:\\' })
    expect(new Headers(init.headers).get('x-request-id')).toBeNull()
  })

  it('把 {error} 错误体解析为 ApiError', async () => {
    mockFetch(async () =>
      new Response(JSON.stringify({ error: 'boom' }), { status: 400 }),
    )

    await expect(readServerFile('C:\\a.txt')).rejects.toMatchObject({
      name: 'ApiError',
      message: 'HTTP 400：boom',
      status: 400,
    })
  })

  it('非 JSON 错误体保留原始文本', async () => {
    mockFetch(async () => new Response('plain failure', { status: 500 }))

    const error = await readServerFile('C:\\a.txt').catch(
      (reason: unknown) => reason,
    )
    expect(error).toBeInstanceOf(ApiError)
    expect((error as ApiError).message).toBe('HTTP 500：plain failure')
  })
})

describe('写请求', () => {
  it('writeServerFile 带 X-Request-Id 并发送 snake_case 字段', async () => {
    const fetchMock = mockFetch(async () =>
      new Response(
        JSON.stringify({
          path: 'C:\\a.txt',
          content: 'hello',
          hash: 'hash',
        }),
        { status: 200 },
      ),
    )

    const file = await writeServerFile('C:\\a.txt', 'hello', 'old-hash')

    expect(file.hash).toBe('hash')
    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`${API_PREFIX}/server/write-file`)
    expect(new Headers(init.headers).get('x-request-id')).toBeTruthy()
    expect(JSON.parse(String(init.body))).toEqual({
      path: 'C:\\a.txt',
      content: 'hello',
      expected_hash: 'old-hash',
    })
  })

  it('resolveToolInteraction 把交互结果还原为 externally-tagged snake_case', async () => {
    const fetchMock = mockFetch(async () => new Response(null, { status: 204 }))

    await resolveToolInteraction('agent-1', 7, {
      Question: {
        answers: [{ selectedOptions: [1], freeAnswer: 'Go' }],
      },
    })

    const [, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(JSON.parse(String(init.body))).toEqual({
      agent_id: 'agent-1',
      interaction_id: 7,
      interaction_result: {
        Question: {
          answers: [{ selected_options: [1], free_answer: 'Go' }],
        },
      },
    })
  })

  it('interactionResultToWire 保留 Approval / None', () => {
    expect(
      interactionResultToWire({
        Approval: { isApproved: false, rejectReason: 'too risky' },
      }),
    ).toEqual({
      Approval: { is_approved: false, reject_reason: 'too risky' },
    })
    expect(interactionResultToWire('None')).toBe('None')
  })

  it('messageAgent 按 agent_id、text、media、preview 顺序构建 FormData', async () => {
    const fetchMock = mockFetch(async () => new Response(null, { status: 204 }))
    const attachments: PendingAttachmentPayload[] = [
      {
        media: new Blob(['a'], { type: 'image/png' }),
        mediaName: 'a.png',
        preview: new Blob(['p'], { type: 'image/webp' }),
        previewName: 'p.webp',
      },
      {
        media: new Blob(['b'], { type: 'image/jpeg' }),
        mediaName: 'b.jpg',
      },
    ]

    await messageAgent('agent-1', 'hello', attachments)

    const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit]
    expect(url).toBe(`${API_PREFIX}/agent/message-agent`)
    expect(new Headers(init.headers).get('x-request-id')).toBeTruthy()
    expect(new Headers(init.headers).get('content-type')).toBeNull()

    const form = init.body as FormData
    expect(Array.from(form.keys())).toEqual([
      'agent_id',
      'text',
      'media',
      'preview',
      'media',
    ])
    expect(form.get('agent_id')).toBe('agent-1')
    expect(form.get('text')).toBe('hello')
  })
})
