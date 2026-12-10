/**
 * 后端 HTTP API 基础层。
 *
 * - 开发环境（`import.meta.env.DEV`）统一使用 `/api` 前缀，生产环境与 API 同源；
 * - 所有写操作自动生成 `X-Request-Id`；
 * - 错误响应按 `{ "error": "..." }` 解析为 {@link ApiError}；
 * - 所有模块级代码都是纯声明，不会在 import 或渲染时发起请求。
 */

import {
  fromWire,
  parseAgent,
  parseAgentPreset,
  parseAgentSnapshot,
  parseDirectoryListing,
  parseMessage,
  parseProviders,
  parseServerFile,
  parseUsageStatisticsPage,
} from '../types/contract'
import type {
  Agent,
  AgentCommand,
  AgentPreset,
  AgentSnapshot,
  DirectoryListing,
  Format,
  InteractionResult,
  Message,
  NetworkParameter,
  Preset,
  Provider,
  ServerFile,
  UsageStatisticsPage,
  UsageStatisticsQuery,
} from '../types/contract'

/** 开发服务器代理前缀；生产构建直接与 API 同源。 */
export const API_PREFIX: string = import.meta.env.DEV ? '/api' : ''

/** 拼接后端路径；`path` 必须以 `/` 开头。 */
export function apiUrl(path: string): string {
  return `${API_PREFIX}${path}`
}

export class ApiError extends Error {
  readonly status?: number

  constructor(message: string, status?: number) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }
}

function createRequestId(): string {
  const cryptoApi = globalThis.crypto
  if (cryptoApi !== undefined && typeof cryptoApi.randomUUID === 'function') {
    return cryptoApi.randomUUID()
  }
  return `web-${Date.now()}-${Math.floor(Math.random() * 1_000_000_000)}`
}

function describeNetworkError(error: unknown): ApiError {
  if (error instanceof ApiError) {
    return error
  }
  if (error instanceof Error && error.message.trim().length > 0) {
    return new ApiError(error.message)
  }
  return new ApiError('网络连接失败或服务端不可用')
}

/**
 * 从非 2xx 响应构造错误：优先取 JSON `{ "error": "..." }`，否则使用原始文本。
 */
export async function apiErrorFromResponse(response: Response): Promise<ApiError> {
  let body = ''
  try {
    body = await response.text()
  } catch {
    // 读取错误响应体失败时只保留状态码。
  }

  let message = body
  if (body.length > 0) {
    try {
      const parsed: unknown = JSON.parse(body)
      if (
        parsed !== null &&
        typeof parsed === 'object' &&
        typeof (parsed as { error?: unknown }).error === 'string' &&
        (parsed as { error: string }).error.length > 0
      ) {
        message = (parsed as { error: string }).error
      }
    } catch {
      // 非 JSON 错误体：保留原文。
    }
  }

  const suffix = message.length > 0 ? `：${message}` : ''
  return new ApiError(`HTTP ${response.status}${suffix}`, response.status)
}

interface RequestOptions {
  body?: BodyInit
  headers?: HeadersInit
  mutation?: boolean
}

async function request(path: string, options: RequestOptions = {}): Promise<Response> {
  const headers = new Headers(options.headers)
  if (options.mutation === true) {
    headers.set('X-Request-Id', createRequestId())
  }

  let response: Response
  try {
    response = await fetch(apiUrl(path), {
      method: 'POST',
      headers,
      body: options.body,
    })
  } catch (error) {
    throw describeNetworkError(error)
  }

  if (!response.ok) {
    throw await apiErrorFromResponse(response)
  }
  return response
}

async function responseBody(response: Response): Promise<unknown> {
  const text = await response.text()
  if (text.length === 0) {
    return null
  }
  try {
    return JSON.parse(text)
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error)
    throw new ApiError(`JSON 数据无效：${message}`)
  }
}

async function postJsonRaw(
  path: string,
  body: unknown,
  mutation = false,
): Promise<unknown> {
  const response = await request(path, {
    body: JSON.stringify(body),
    headers: { 'Content-Type': 'application/json' },
    mutation,
  })
  return responseBody(response)
}

async function postEmptyRaw(path: string): Promise<unknown> {
  return responseBody(await request(path))
}

async function postJsonVoid(path: string, body: unknown): Promise<void> {
  await request(path, {
    body: JSON.stringify(body),
    headers: { 'Content-Type': 'application/json' },
    mutation: true,
  })
}

function asArray(value: unknown, what: string): unknown[] {
  if (!Array.isArray(value)) {
    throw new ApiError(`${what} 必须是 JSON 数组`)
  }
  return value
}

function networkParameterToWire(parameter: NetworkParameter): Record<string, number> {
  return {
    connection_timeout: parameter.connectionTimeout,
    streaming_first_token_timeout: parameter.streamingFirstTokenTimeout,
    streaming_sse_timeout: parameter.streamingSseTimeout,
    non_streaming_response_timeout: parameter.nonStreamingResponseTimeout,
  }
}

// ---------------------------------------------------------------------------
// 只读接口
// ---------------------------------------------------------------------------

export async function listProviders(): Promise<Provider[]> {
  return parseProviders(await postEmptyRaw('/provider/list-available-provider'))
}

export async function listPresets(): Promise<AgentPreset[]> {
  const raw = await postEmptyRaw('/agent-preset/list-agent-presets')
  return asArray(raw, 'AgentPreset 列表').map((item) => parseAgentPreset(item))
}

export async function listAgents(): Promise<Agent[]> {
  const raw = await postEmptyRaw('/agent/list-agents')
  return asArray(raw, 'Agent 列表').map((item) => parseAgent(item))
}

/** `path` 为 `null` 时从虚拟根（Windows 盘符列表 / 其他平台 `/`）开始。 */
export async function listDirectory(
  path: string | null = null,
): Promise<DirectoryListing> {
  return parseDirectoryListing(
    await postJsonRaw('/server/list-directory', { path }),
  )
}

export async function readServerFile(path: string): Promise<ServerFile> {
  return parseServerFile(await postJsonRaw('/server/read-file', { path }))
}

export async function writeServerFile(
  path: string,
  content: string,
  expectedHash: string,
): Promise<ServerFile> {
  return parseServerFile(
    await postJsonRaw(
      '/server/write-file',
      { path, content, expected_hash: expectedHash },
      true,
    ),
  )
}

export async function getAgentSnapshot(agentId: string): Promise<AgentSnapshot> {
  return parseAgentSnapshot(
    await postJsonRaw('/agent/get-agent-snapshot', { agent_id: agentId }),
  )
}

/** 获取 `beforeMessageId` 之前的一页历史；传 0 表示从最新一页开始。 */
export async function getAgentHistory(
  agentId: string,
  beforeMessageId: number,
): Promise<Message[]> {
  const raw = await postJsonRaw('/agent/get-agent-history', {
    agent_id: agentId,
    message_id: beforeMessageId,
  })
  return asArray(raw, 'Message 列表').map((item) => parseMessage(item))
}

export async function queryUsageStatistics(
  query: UsageStatisticsQuery,
): Promise<UsageStatisticsPage> {
  return parseUsageStatisticsPage(
    await postJsonRaw('/usage-statistics/query-usage-statistics', {
      start_time: query.startTime,
      end_time: query.endTime,
      provider_id: query.providerId,
      model_id: query.modelId,
      page: query.page,
      page_size: query.pageSize,
    }),
  )
}

// ---------------------------------------------------------------------------
// Agent 写操作
// ---------------------------------------------------------------------------

export interface CreateAgentParams {
  name: string
  preset: string
  cwd: string
}

export async function createAgent(params: CreateAgentParams): Promise<Agent> {
  return parseAgent(
    await postJsonRaw(
      '/agent/create-agent',
      {
        agent_name: params.name,
        agent_preset_name: params.preset,
        cwd: params.cwd,
      },
      true,
    ),
  )
}

export async function archiveAgent(agentId: string): Promise<Agent> {
  return parseAgent(
    await postJsonRaw('/agent/archive-agent', { agent_id: agentId }, true),
  )
}

export async function unarchiveAgent(agentId: string): Promise<Agent> {
  return parseAgent(
    await postJsonRaw('/agent/unarchive-agent', { agent_id: agentId }, true),
  )
}

export async function deleteAgent(agentId: string): Promise<Agent> {
  return parseAgent(
    await postJsonRaw('/agent/delete-agent', { agent_id: agentId }, true),
  )
}

export interface AgentConfigParameter {
  providerId: string
  modelId: string
  format: Format
  preset: Preset
  /** `null` / 省略表示不更新 key。 */
  key?: string | null
  networkParameter: NetworkParameter
  /** 网络异常重试次数；0 表示不重试，负数表示无限重试。 */
  networkErrorRetry: number
  /** 服务端错误重试次数；0 表示不重试，负数表示无限重试。 */
  serverErrorRetry: number
  /** 模型输出异常重试次数；0 表示不重试，负数表示无限重试。 */
  malformedOutputRetry: number
  /** 缓存保活间隔，单位为分钟；0 表示关闭。 */
  cacheHeartbeatInterval: number
  cacheHeartbeatMinimalContext: number
  /** 自动批准所有审批。 */
  autoMode: boolean
}

export async function configAgent(
  agentId: string,
  parameter: AgentConfigParameter,
): Promise<Agent> {
  return parseAgent(
    await postJsonRaw(
      '/agent/config-agent',
      {
        agent_id: agentId,
        parameter: {
          provider_id: parameter.providerId,
          model_id: parameter.modelId,
          format: parameter.format,
          preset: parameter.preset,
          key: parameter.key ?? null,
          network_parameter: networkParameterToWire(parameter.networkParameter),
          network_error_retry: parameter.networkErrorRetry,
          server_error_retry: parameter.serverErrorRetry,
          malformed_output_retry: parameter.malformedOutputRetry,
          cache_heartbeat_interval: parameter.cacheHeartbeatInterval,
          cache_heartbeat_minimal_context:
            parameter.cacheHeartbeatMinimalContext,
          auto_mode: parameter.autoMode,
        },
      },
      true,
    ),
  )
}

export async function toggleCacheHeartbeat(
  agentId: string,
  maxCacheHeartbeatTime: number | null,
): Promise<Agent> {
  return parseAgent(
    await postJsonRaw(
      '/agent/toggle-cache-heartbeat',
      {
        agent_id: agentId,
        max_cache_heartbeat_time: maxCacheHeartbeatTime,
      },
      true,
    ),
  )
}

export async function commandAgent(
  agentId: string,
  command: AgentCommand,
): Promise<void> {
  await postJsonVoid('/agent/command-agent', {
    agent_id: agentId,
    agent_command: command,
  })
}

export async function userMessageCutIn(inboxId: number): Promise<void> {
  await postJsonVoid('/agent/user-message-cut-in', { inbox_id: inboxId })
}

export async function cancelAsyncTool(
  agentId: string,
  asyncToolExecutionId: string,
): Promise<void> {
  await postJsonVoid('/agent/cancel-async-tool', {
    agent_id: agentId,
    async_tool_execution_id: asyncToolExecutionId,
  })
}

/** 把 camelCase 的交互结果还原成后端 serde 的 externally-tagged snake_case 表示。 */
export function interactionResultToWire(result: InteractionResult): unknown {
  if (result === 'None') {
    return 'None'
  }
  if ('Approval' in result) {
    return {
      Approval: {
        is_approved: result.Approval.isApproved,
        reject_reason: result.Approval.rejectReason,
      },
    }
  }
  return {
    Question: {
      answers: result.Question.answers.map((answer) => ({
        selected_options: answer.selectedOptions,
        free_answer: answer.freeAnswer,
      })),
    },
  }
}

export async function resolveToolInteraction(
  agentId: string,
  interactionId: number,
  result: InteractionResult,
): Promise<void> {
  await postJsonVoid('/agent/resolve-tool-interaction', {
    agent_id: agentId,
    interaction_id: interactionId,
    interaction_result: interactionResultToWire(result),
  })
}

export interface PendingAttachmentPayload {
  /** 原始媒体（通常是 `File`）。 */
  media: Blob
  /** 覆盖上传文件名；默认使用 `File.name`。 */
  mediaName?: string
  /** 可选的 WebP 预览；始终紧跟对应的 media 之后 append。 */
  preview?: Blob
  /** 覆盖预览文件名；默认 `preview.webp`。 */
  previewName?: string
}

function blobFileName(blob: Blob, fallback: string): string {
  const name = (blob as { name?: unknown }).name
  return typeof name === 'string' && name.length > 0 ? name : fallback
}

/**
 * 发送用户消息。
 *
 * multipart 字段顺序固定为 `agent_id`、`text`，随后按附件列表顺序写入
 * `media`，若该附件有预览则紧接着写入 `preview`。批次之间不会把 media 集中到前面。
 */
export async function messageAgent(
  agentId: string,
  text: string,
  attachments: readonly PendingAttachmentPayload[] = [],
): Promise<void> {
  const form = new FormData()
  form.append('agent_id', agentId)
  form.append('text', text)
  for (const attachment of attachments) {
    form.append(
      'media',
      attachment.media,
      attachment.mediaName ??
        blobFileName(attachment.media, 'media.bin'),
    )
    if (attachment.preview !== undefined) {
      form.append(
        'preview',
        attachment.preview,
        attachment.previewName ?? 'preview.webp',
      )
    }
  }

  // 不手工设置 Content-Type，让浏览器生成 multipart boundary。
  await request('/agent/message-agent', { body: form, mutation: true })
}

// ---------------------------------------------------------------------------
// Agent Preset 写操作
// ---------------------------------------------------------------------------

export interface UpsertPresetParams {
  name: string
  description: string
  providerId: string
  modelId: string
  format: Format
  preset: Preset
  /** 新建时必须提供；更新时 `null` / 省略表示保留现有 key。 */
  key?: string | null
  networkParameter: NetworkParameter
  networkErrorRetry: number
  serverErrorRetry: number
  malformedOutputRetry: number
  cacheHeartbeatInterval: number
  cacheHeartbeatMinimalContext: number
}

export async function upsertPreset(params: UpsertPresetParams): Promise<AgentPreset> {
  return parseAgentPreset(
    await postJsonRaw(
      '/agent-preset/upsert-agent-preset',
      {
        name: params.name,
        description: params.description,
        provider_id: params.providerId,
        model_id: params.modelId,
        format: params.format,
        preset: params.preset,
        key: params.key ?? null,
        network_parameter: networkParameterToWire(params.networkParameter),
        network_error_retry: params.networkErrorRetry,
        server_error_retry: params.serverErrorRetry,
        malformed_output_retry: params.malformedOutputRetry,
        cache_heartbeat_interval: params.cacheHeartbeatInterval,
        cache_heartbeat_minimal_context: params.cacheHeartbeatMinimalContext,
      },
      true,
    ),
  )
}

export async function deletePreset(name: string): Promise<AgentPreset> {
  return parseAgentPreset(
    await postJsonRaw('/agent-preset/delete-agent-preset', { name }, true),
  )
}

// ---------------------------------------------------------------------------
// 媒体 URL
// ---------------------------------------------------------------------------

/** 原始媒体或预览的 GET URL；`preview=true` 时使用 `/blob/get-preview/{id}`。 */
export function blobUrl(mediaId: string, preview = false): string {
  const endpoint = preview ? 'get-preview' : 'get-media'
  return apiUrl(`/blob/${endpoint}/${encodeURIComponent(mediaId)}`)
}

// 保持 `fromWire` 在公开契约中的可用性（供调用方处理自定义响应）。
export { fromWire }
