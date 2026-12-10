/**
 * Assemboratory 后端 HTTP/SSE 契约。
 *
 * 后端使用 serde 默认表示：
 * - 结构体字段在 JSON 中是 snake_case（唯一例外是 `AgentSnapshot.asyncToolCalls`）；
 * - 枚举在 JSON 中是 externally-tagged，即 `{ "Variant": payload }` 或 `"UnitVariant"`。
 *
 * 为了让 React 代码使用更自然的 camelCase，本模块的类型字段统一为 camelCase，
 * 并提供 `fromWire` / `parse*` 在运行时把后端 JSON 归一化过来。
 * 归一化器同时接受 camelCase 键，因此对已经归一化的对象幂等。
 */

// ---------------------------------------------------------------------------
// 基础枚举（均是 serde unit variant，JSON 中是字符串）
// ---------------------------------------------------------------------------

export type Format = 'OpenAIChatCompletions'

export type Preset = 'Off' | 'Low' | 'Medium' | 'High' | 'Max'

export type Modality = 'Text' | 'Image' | 'Video' | 'Audio'

export type ActorState =
  | 'NoActor'
  | 'Running'
  | 'Pausing'
  | 'Paused'
  | 'Stopping'
  | 'Stopped'

export type MessageType =
  | 'System'
  | 'User'
  | 'Cot'
  | 'Output'
  | 'ToolCall'
  | 'ToolResult'

export type FinishReason =
  | 'Stop'
  | 'Length'
  | 'ContentFilter'
  | 'ToolCalls'
  | 'InsufficientSystemResource'
  | 'Aborted'
  | 'Sensitive'
  | 'ModelContextWindowExceeded'
  | 'NetworkError'

/** 后端 `service::agent_command_hub::AgentCommand`。 */
export type AgentCommand = 'Pause' | 'Stop' | 'Resume'

export type ProviderTag =
  | 'CommandCode'
  | 'OpencodeGo'
  | 'DeepSeek'
  | 'KimiForCodingCN'
  | 'MiniMaxTokenPlanCN'

export type ModelTag =
  | 'DeepseekFlash'
  | 'GlmFlash'
  | 'LingFlash'
  | 'KimiK31Pro'
  | 'MiniMaxM4'

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

export interface NetworkParameter {
  connectionTimeout: number
  streamingFirstTokenTimeout: number
  streamingSseTimeout: number
  nonStreamingResponseTimeout: number
}

export interface Model {
  id: string
  name: string
  formats: Format[]
  presets: Preset[]
  inputModalities: Modality[]
  outputModalities: Modality[]
  /** 模型上下文窗口上限；0 表示元数据未提供。 */
  contextLimit: number
  modelTag?: ModelTag
}

export interface Provider {
  id: string
  name: string
  models: Model[]
  /** 后端是 `HashMap<Format, String>`，键为 Format 变体名（如 `OpenAIChatCompletions`）。 */
  endpoints?: Partial<Record<Format, string>>
  providerTag?: ProviderTag
}

export interface ToolSpec {
  name: string
  description: string
  parametersSchema: unknown
}

// ---------------------------------------------------------------------------
// Agent / AgentPreset
// ---------------------------------------------------------------------------

export interface Agent {
  id: string
  parentId: string | null
  name: string
  /** 创建时确定的工作目录；创建后不可修改。 */
  cwd: string
  autoMode: boolean
  providerId: string
  modelId: string
  format: Format
  preset: Preset
  networkParameter: NetworkParameter
  networkErrorRetry: number
  serverErrorRetry: number
  malformedOutputRetry: number
  contextSize: number
  latestTps: number
  /** 最近一次成功请求的缓存命中率，范围 0.0–1.0。 */
  latestCacheHitRate: number
  cacheHeartbeatInterval: number
  cacheHeartbeatMinimalContext: number
  lastInferenceRequestTime: number | null
  lastCacheHeartbeatTime: number | null
  maxCacheHeartbeatTime: number | null
  initialTools: ToolSpec[]
  actorRunning: boolean
  archived: boolean
  actorState: ActorState
  error: string | null
  createdAt: number
}

export interface AgentPreset {
  name: string
  description: string
  providerId: string
  modelId: string
  format: Format
  preset: Preset
  networkParameter: NetworkParameter
  networkErrorRetry: number
  serverErrorRetry: number
  malformedOutputRetry: number
  cacheHeartbeatInterval: number
  cacheHeartbeatMinimalContext: number
}

// ---------------------------------------------------------------------------
// 目录与文件
// ---------------------------------------------------------------------------

export interface DirectoryEntry {
  name: string
  path: string
}

export interface FileEntry {
  name: string
  path: string
}

/**
 * `currentPath` 为 `null` 表示虚拟根：Windows 下列出盘符，其他平台从 `/` 开始。
 * 是否能继续向上只看 `canGoUp`，不能根据 `parentPath` 判断。
 */
export interface DirectoryListing {
  currentPath: string | null
  parentPath: string | null
  canGoUp: boolean
  directories: DirectoryEntry[]
  files: FileEntry[]
}

export interface ServerFile {
  path: string
  content: string
  /** 基于原始字节计算的 64 位小写十六进制 SHA-256。 */
  hash: string
}

// ---------------------------------------------------------------------------
// 消息与媒体
// ---------------------------------------------------------------------------

export interface Media {
  id: string
  position: number
  mime: string
  size: number
  hasPreview: boolean
  /** 历史消息媒体携带；来自 `MessageMediaVO`。 */
  messageId?: number
  /** inbox 媒体携带；来自 `InboxMediaVO`。 */
  inboxId?: number
}

export interface Message {
  id: number
  agentId: string
  /** 只有 inbox 中的消息使用该字段；历史消息缺省为 false。 */
  cutIn: boolean
  messageType: MessageType
  text: string | null
  toolCallId: string | null
  toolName: string | null
  toolArguments: string | null
  asyncToolExecutionId: string | null
  createdAt: number
  medias: Media[]
}

export interface AsyncToolCallInfo {
  asyncToolExecutionId: string
  toolExecutionId: string
  agentId: string
  callMessageId: number
  toolName: string
  toolParameter: string
}

// ---------------------------------------------------------------------------
// 工具交互（externally-tagged）
// ---------------------------------------------------------------------------

export interface QuestionOption {
  brief: string
  detail: string | null
}

export interface Question {
  brief: string
  detail: string | null
  options: QuestionOption[]
  multiple: boolean | null
}

export interface QuestionAnswer {
  /** 被选中的候选项在对应问题 options 中的下标。 */
  selectedOptions: number[]
  freeAnswer: string
}

export type Interaction =
  | { Approval: { message: string } }
  | { Question: { questions: Question[] } }
  | 'None'

export type InteractionResult =
  | { Approval: { isApproved: boolean; rejectReason: string } }
  | { Question: { answers: QuestionAnswer[] } }
  | 'None'

export interface PendingInteraction {
  interactionId: number
  interaction: Interaction
}

// ---------------------------------------------------------------------------
// 快照
// ---------------------------------------------------------------------------

export interface AgentSnapshot {
  message: Message[]
  inbox: Message[]
  asyncToolCalls: AsyncToolCallInfo[]
  interactions: PendingInteraction[]
}

// ---------------------------------------------------------------------------
// 推理增量与 Agent 事件（externally-tagged）
// ---------------------------------------------------------------------------

export interface CotDelta {
  text: string
}

export interface OutputDelta {
  text: string
}

export interface ModelUsage {
  promptTokens: number
  completionTokens: number
  cacheHitTokens: number | null
  cacheMissTokens: number | null
  reasoningTokens: number | null
}

export type ModelDelta =
  | { Cot: CotDelta }
  | { Output: OutputDelta }
  | { ToolCallId: { index: number; text: string } }
  | { ToolCallName: { index: number; text: string } }
  | { ToolCallArguments: { index: number; text: string } }
  | { Usage: ModelUsage }
  | { Finish: FinishReason }

export type AgentEvent =
  | { NewInbox: { inbox: Message } }
  | { InboxRemoved: { inboxId: number } }
  | { MessageAppended: { message: Message } }
  | 'InferenceStarted'
  | { ModelDelta: { delta: ModelDelta } }
  | { InferenceFinished: { isError: boolean } }
  | { AsyncToolExecStarted: { asyncToolInfo: AsyncToolCallInfo } }
  | { AsyncToolExecFinished: { asyncToolExecutionId: string } }
  | 'FinalOutput'
  | { NewInteraction: { interaction: PendingInteraction } }
  | { InteractionResolved: { interactionId: number } }

export type ServerEvent =
  | { AgentCreate: { agent: Agent } }
  | { AgentUpdate: { agent: Agent } }
  | { AgentDelete: { agentId: string } }

// ---------------------------------------------------------------------------
// 用量统计
// ---------------------------------------------------------------------------

export interface UsageStatisticsQuery {
  /** 包含起始时间的 Unix 毫秒时间戳。 */
  startTime: number | null
  /** 包含结束时间的 Unix 毫秒时间戳。 */
  endTime: number | null
  providerId: string | null
  modelId: string | null
  page: number
  pageSize: number
}

export interface UsageStatisticsRecord {
  id: number
  createdAt: number
  providerId: string
  modelId: string
  promptTokens: number | null
  cacheHitTokens: number | null
  cacheMissTokens: number | null
  completionTokens: number | null
  reasoningTokens: number | null
  outputTokens: number | null
}

export interface UsageStatisticsSummary {
  requestCount: number
  promptTokens: number
  cacheHitTokens: number
  cacheMissTokens: number
  completionTokens: number
  reasoningTokens: number
  outputTokens: number
}

export interface UsageStatisticsPage {
  rows: UsageStatisticsRecord[]
  /** 覆盖全部筛选结果，而不仅是当前页。 */
  summary: UsageStatisticsSummary
  total: number
  page: number
  pageSize: number
}

// ---------------------------------------------------------------------------
// 运行时归一化与解析
// ---------------------------------------------------------------------------

export class ContractError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'ContractError'
  }
}

/**
 * 把后端 JSON 的 snake_case 键转换成 camelCase。
 *
 * 首字母大写的键会被保留：externally-tagged 枚举的变体名（`NewInbox`）以及
 * provider `endpoints` 的 Format 键（`OpenAIChatCompletions`）都依赖原样键名。
 */
export function toCamelKey(key: string): string {
  if (key.length === 0 || /^[A-Z]/.test(key)) {
    return key
  }
  return key.replace(/_([a-zA-Z0-9])/g, (_match, character: string) =>
    character.toUpperCase(),
  )
}

/** 递归归一化后端 JSON。对已经 camelCase 的对象幂等。 */
export function fromWire<T>(value: unknown): T {
  if (Array.isArray(value)) {
    return value.map((item) => fromWire(item)) as T
  }
  if (value !== null && typeof value === 'object') {
    const source = value as Record<string, unknown>
    const target: Record<string, unknown> = {}
    for (const [key, item] of Object.entries(source)) {
      target[toCamelKey(key)] = fromWire(item)
    }
    return target as T
  }
  return value as T
}

function record(value: unknown, what: string): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) {
    throw new ContractError(`${what} 必须是 JSON 对象`)
  }
  return value as Record<string, unknown>
}

function expectArray(value: unknown, what: string): unknown[] {
  if (!Array.isArray(value)) {
    throw new ContractError(`${what} 必须是 JSON 数组`)
  }
  return value
}

export function parseProvider(raw: unknown): Provider {
  const value = fromWire<Provider>(raw)
  const source = record(value, 'Provider')
  if (typeof source.id !== 'string' || typeof source.name !== 'string') {
    throw new ContractError('Provider 缺少 id 或 name')
  }
  return value
}

export function parseProviders(raw: unknown): Provider[] {
  return expectArray(raw, 'Provider 列表').map((item) => parseProvider(item))
}

export function parseAgent(raw: unknown): Agent {
  const value = fromWire<Agent>(raw)
  const source = record(value, 'Agent')
  if (typeof source.id !== 'string' || typeof source.name !== 'string') {
    throw new ContractError('Agent 缺少 id 或 name')
  }
  return value
}

export function parseAgentPreset(raw: unknown): AgentPreset {
  const value = fromWire<AgentPreset>(raw)
  const source = record(value, 'AgentPreset')
  if (typeof source.name !== 'string') {
    throw new ContractError('AgentPreset 缺少 name')
  }
  return value
}

export function parseMessage(raw: unknown): Message {
  const value = fromWire<Message>(raw)
  const source = record(value, 'Message')
  if (typeof source.id !== 'number' || typeof source.agentId !== 'string') {
    throw new ContractError('Message 缺少 id 或 agentId')
  }
  return {
    ...value,
    cutIn: source.cutIn === true,
    medias: Array.isArray(source.medias) ? value.medias : [],
  }
}

export function parseAgentSnapshot(raw: unknown): AgentSnapshot {
  const value = fromWire<AgentSnapshot>(raw)
  const source = record(value, 'AgentSnapshot')
  return {
    message: expectArray(source.message, 'AgentSnapshot.message').map((item) =>
      parseMessage(item),
    ),
    inbox: expectArray(source.inbox, 'AgentSnapshot.inbox').map((item) =>
      parseMessage(item),
    ),
    asyncToolCalls: Array.isArray(source.asyncToolCalls)
      ? value.asyncToolCalls
      : [],
    interactions: Array.isArray(source.interactions)
      ? value.interactions
      : [],
  }
}

export function parseDirectoryListing(raw: unknown): DirectoryListing {
  const value = fromWire<DirectoryListing>(raw)
  const source = record(value, 'DirectoryListing')
  return {
    currentPath:
      typeof source.currentPath === 'string' ? source.currentPath : null,
    parentPath: typeof source.parentPath === 'string' ? source.parentPath : null,
    canGoUp: source.canGoUp === true,
    directories: expectArray(
      source.directories,
      'DirectoryListing.directories',
    ) as DirectoryEntry[],
    files: expectArray(source.files, 'DirectoryListing.files') as FileEntry[],
  }
}

export function parseServerFile(raw: unknown): ServerFile {
  const value = fromWire<ServerFile>(raw)
  const source = record(value, 'ServerFile')
  if (typeof source.path !== 'string' || typeof source.content !== 'string') {
    throw new ContractError('ServerFile 缺少 path 或 content')
  }
  return value
}

export function parseUsageStatisticsPage(raw: unknown): UsageStatisticsPage {
  const value = fromWire<UsageStatisticsPage>(raw)
  const source = record(value, 'UsageStatisticsPage')
  return {
    ...value,
    rows: expectArray(source.rows, 'UsageStatisticsPage.rows') as UsageStatisticsRecord[],
  }
}

const AGENT_EVENT_TAGS = new Set([
  'NewInbox',
  'InboxRemoved',
  'MessageAppended',
  'InferenceStarted',
  'ModelDelta',
  'InferenceFinished',
  'AsyncToolExecStarted',
  'AsyncToolExecFinished',
  'FinalOutput',
  'NewInteraction',
  'InteractionResolved',
])

const SERVER_EVENT_TAGS = new Set([
  'AgentCreate',
  'AgentUpdate',
  'AgentDelete',
])

function eventTag(value: unknown): string | null {
  if (typeof value === 'string') {
    return value
  }
  if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
    const keys = Object.keys(value)
    if (keys.length === 1) {
      return keys[0] ?? null
    }
  }
  return null
}

function parseTaggedEvent<T>(
  raw: unknown,
  tags: ReadonlySet<string>,
  what: string,
): T {
  const value = fromWire<unknown>(raw)
  const tag = eventTag(value)
  if (tag === null || !tags.has(tag)) {
    throw new ContractError(`${what} 包含未知变体：${String(tag)}`)
  }
  return value as T
}

export function parseAgentEvent(raw: unknown): AgentEvent {
  return parseTaggedEvent<AgentEvent>(raw, AGENT_EVENT_TAGS, 'AgentEvent')
}

export function parseServerEvent(raw: unknown): ServerEvent {
  return parseTaggedEvent<ServerEvent>(raw, SERVER_EVENT_TAGS, 'ServerEvent')
}
