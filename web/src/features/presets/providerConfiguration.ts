import type {
  Agent,
  AgentPreset,
  Format,
  Model,
  NetworkParameter,
  Preset,
  Provider,
} from '@/types/contract'

/**
 * Provider / Model / 推理参数的可编辑草稿。
 *
 * 数值字段保持字符串，以便用户清空、输入负号或暂时输入非法值时表单不丢字；
 * 提交前使用 {@link parseProviderConfiguration} 统一校验并转成后端需要的数字类型。
 */
export interface ProviderConfigurationDraft {
  providerId: string
  modelId: string
  format: Format
  preset: Preset
  networkParameter: {
    connectionTimeout: string
    streamingFirstTokenTimeout: string
    streamingSseTimeout: string
    nonStreamingResponseTimeout: string
  }
  networkErrorRetry: string
  serverErrorRetry: string
  malformedOutputRetry: string
  cacheHeartbeatInterval: string
  cacheHeartbeatMinimalContext: string
}

/** 校验通过后的 Provider 配置，可直接用于 Preset 或 Agent。 */
export interface ProviderConfiguration {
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

type ProviderConfigurationField =
  | 'providerId'
  | 'modelId'
  | 'format'
  | 'preset'
  | 'connectionTimeout'
  | 'streamingFirstTokenTimeout'
  | 'streamingSseTimeout'
  | 'nonStreamingResponseTimeout'
  | 'networkErrorRetry'
  | 'serverErrorRetry'
  | 'malformedOutputRetry'
  | 'cacheHeartbeatInterval'
  | 'cacheHeartbeatMinimalContext'

export type ProviderConfigurationErrors = Partial<
  Record<ProviderConfigurationField, string>
>

type ProviderConfigurationParseResult =
  | { ok: true; value: ProviderConfiguration; errors: Record<string, never> }
  | { ok: false; errors: ProviderConfigurationErrors }

const DEFAULT_NETWORK_PARAMETER: NetworkParameter = {
  connectionTimeout: 30_000,
  streamingFirstTokenTimeout: 180_000,
  streamingSseTimeout: 30_000,
  nonStreamingResponseTimeout: 120_000,
}

const DEFAULT_PROVIDER_CONFIGURATION_DRAFT: ProviderConfigurationDraft = {
  providerId: '',
  modelId: '',
  format: 'OpenAIChatCompletions',
  preset: 'Medium',
  networkParameter: {
    connectionTimeout: String(DEFAULT_NETWORK_PARAMETER.connectionTimeout),
    streamingFirstTokenTimeout: String(
      DEFAULT_NETWORK_PARAMETER.streamingFirstTokenTimeout,
    ),
    streamingSseTimeout: String(DEFAULT_NETWORK_PARAMETER.streamingSseTimeout),
    nonStreamingResponseTimeout: String(
      DEFAULT_NETWORK_PARAMETER.nonStreamingResponseTimeout,
    ),
  },
  networkErrorRetry: '0',
  serverErrorRetry: '0',
  malformedOutputRetry: '0',
  cacheHeartbeatInterval: '0',
  cacheHeartbeatMinimalContext: '0',
}

const PRESET_LABELS: Record<Preset, string> = {
  Off: '关闭推理',
  Low: '低',
  Medium: '中',
  High: '高',
  Max: '最高',
}

const FORMAT_LABELS: Record<Format, string> = {
  OpenAIChatCompletions: 'OpenAI Chat Completions',
}

export function presetLabel(preset: Preset): string {
  return PRESET_LABELS[preset] ?? preset
}

export function formatLabel(format: Format): string {
  return FORMAT_LABELS[format] ?? format
}

type ProviderConfigurationSource = Pick<
  AgentPreset | Agent,
  | 'providerId'
  | 'modelId'
  | 'format'
  | 'preset'
  | 'networkParameter'
  | 'networkErrorRetry'
  | 'serverErrorRetry'
  | 'malformedOutputRetry'
  | 'cacheHeartbeatInterval'
  | 'cacheHeartbeatMinimalContext'
>

export function emptyProviderConfigurationDraft(): ProviderConfigurationDraft {
  return {
    ...DEFAULT_PROVIDER_CONFIGURATION_DRAFT,
    networkParameter: { ...DEFAULT_PROVIDER_CONFIGURATION_DRAFT.networkParameter },
  }
}

/** 把 Preset/Agent 上的数字配置转换成可编辑草稿。 */
export function providerConfigurationToDraft(
  source: ProviderConfigurationSource,
): ProviderConfigurationDraft {
  return {
    providerId: source.providerId,
    modelId: source.modelId,
    format: source.format,
    preset: source.preset,
    networkParameter: {
      connectionTimeout: String(source.networkParameter.connectionTimeout),
      streamingFirstTokenTimeout: String(
        source.networkParameter.streamingFirstTokenTimeout,
      ),
      streamingSseTimeout: String(source.networkParameter.streamingSseTimeout),
      nonStreamingResponseTimeout: String(
        source.networkParameter.nonStreamingResponseTimeout,
      ),
    },
    networkErrorRetry: String(source.networkErrorRetry),
    serverErrorRetry: String(source.serverErrorRetry),
    malformedOutputRetry: String(source.malformedOutputRetry),
    cacheHeartbeatInterval: String(source.cacheHeartbeatInterval),
    cacheHeartbeatMinimalContext: String(source.cacheHeartbeatMinimalContext),
  }
}

export function findProvider(
  providers: readonly Provider[],
  providerId: string,
): Provider | undefined {
  return providers.find((provider) => provider.id === providerId)
}

export function findModel(
  providers: readonly Provider[],
  providerId: string,
  modelId: string,
): Model | undefined {
  return findProvider(providers, providerId)?.models.find(
    (model) => model.id === modelId,
  )
}

function pickFormat(model: Model | undefined, current: Format): Format {
  if (model === undefined || model.formats.length === 0) {
    return current
  }
  return model.formats.includes(current) ? current : model.formats[0]
}

function pickPreset(model: Model | undefined, current: Preset): Preset {
  if (model === undefined || model.presets.length === 0) {
    return current
  }
  return model.presets.includes(current) ? current : model.presets[0]
}

/** 切换 Provider 时自动选第一个模型，并让格式/推理强度落在模型支持范围内。 */
export function applyProviderSelection(
  draft: ProviderConfigurationDraft,
  providers: readonly Provider[],
  providerId: string,
): ProviderConfigurationDraft {
  const model = findProvider(providers, providerId)?.models[0]
  return {
    ...draft,
    providerId,
    modelId: model?.id ?? '',
    format: pickFormat(model, draft.format),
    preset: pickPreset(model, draft.preset),
  }
}

/**
 * Provider 元数据到达后补齐空白的 Provider / 模型选择，
 * 避免出现“有 Provider 但无法提交”的空模型。草稿已经完整时原样返回。
 */
export function completeProviderConfigurationDraft(
  draft: ProviderConfigurationDraft,
  providers: readonly Provider[],
): ProviderConfigurationDraft {
  if (providers.length === 0) {
    return draft
  }
  if (draft.providerId === '') {
    return applyProviderSelection(draft, providers, providers[0].id)
  }
  if (draft.modelId === '') {
    const provider = findProvider(providers, draft.providerId)
    if (provider !== undefined && provider.models.length > 0) {
      return applyProviderSelection(draft, providers, draft.providerId)
    }
  }
  return draft
}

/** 切换模型时保留仍然合法的格式与推理强度，否则回落到模型支持的第一项。 */
export function applyModelSelection(
  draft: ProviderConfigurationDraft,
  providers: readonly Provider[],
  modelId: string,
): ProviderConfigurationDraft {
  const model = findModel(providers, draft.providerId, modelId)
  return {
    ...draft,
    modelId,
    format: pickFormat(model, draft.format),
    preset: pickPreset(model, draft.preset),
  }
}

function parseInteger(
  raw: string,
  field: string,
  errors: ProviderConfigurationErrors,
  options: { min?: number } = {},
): number {
  const value = raw.trim()
  if (value === '') {
    errors[field as ProviderConfigurationField] = '不能为空'
    return 0
  }
  const parsed = Number(value)
  if (!Number.isSafeInteger(parsed)) {
    errors[field as ProviderConfigurationField] = '必须是整数'
    return 0
  }
  if (options.min !== undefined && parsed < options.min) {
    errors[field as ProviderConfigurationField] =
      options.min === 1 ? '必须大于 0' : `不能小于 ${options.min}`
  }
  return parsed
}

/**
 * 校验并转换 Provider 配置。
 *
 * 与后端保持一致：网络超时必须大于 0；缓存保活间隔与最小上下文不能为负；
 * 重试次数允许 0（不重试）与负数（无限重试）。
 */
export function parseProviderConfiguration(
  draft: ProviderConfigurationDraft,
  providers: readonly Provider[],
): ProviderConfigurationParseResult {
  const errors: ProviderConfigurationErrors = {}

  const provider = findProvider(providers, draft.providerId)
  if (draft.providerId === '') {
    errors.providerId = '请选择 Provider'
  } else if (provider === undefined) {
    errors.providerId = 'Provider 已不可用，请重新选择'
  }

  const model = provider?.models.find((item) => item.id === draft.modelId)
  if (draft.modelId === '') {
    errors.modelId = '请选择模型'
  } else if (model === undefined) {
    errors.modelId = '模型不属于当前 Provider，请重新选择'
  } else {
    if (!model.formats.includes(draft.format)) {
      errors.format = '当前模型不支持该接口格式'
    }
    if (!model.presets.includes(draft.preset)) {
      errors.preset = '当前模型不支持该推理强度'
    }
  }

  const networkParameter: NetworkParameter = {
    connectionTimeout: parseInteger(
      draft.networkParameter.connectionTimeout,
      'connectionTimeout',
      errors,
      { min: 1 },
    ),
    streamingFirstTokenTimeout: parseInteger(
      draft.networkParameter.streamingFirstTokenTimeout,
      'streamingFirstTokenTimeout',
      errors,
      { min: 1 },
    ),
    streamingSseTimeout: parseInteger(
      draft.networkParameter.streamingSseTimeout,
      'streamingSseTimeout',
      errors,
      { min: 1 },
    ),
    nonStreamingResponseTimeout: parseInteger(
      draft.networkParameter.nonStreamingResponseTimeout,
      'nonStreamingResponseTimeout',
      errors,
      { min: 1 },
    ),
  }

  const networkErrorRetry = parseInteger(
    draft.networkErrorRetry,
    'networkErrorRetry',
    errors,
  )
  const serverErrorRetry = parseInteger(
    draft.serverErrorRetry,
    'serverErrorRetry',
    errors,
  )
  const malformedOutputRetry = parseInteger(
    draft.malformedOutputRetry,
    'malformedOutputRetry',
    errors,
  )
  const cacheHeartbeatInterval = parseInteger(
    draft.cacheHeartbeatInterval,
    'cacheHeartbeatInterval',
    errors,
    { min: 0 },
  )
  const cacheHeartbeatMinimalContext = parseInteger(
    draft.cacheHeartbeatMinimalContext,
    'cacheHeartbeatMinimalContext',
    errors,
    { min: 0 },
  )

  if (Object.keys(errors).length > 0) {
    return { ok: false, errors }
  }

  return {
    ok: true,
    errors: {},
    value: {
      providerId: draft.providerId,
      modelId: draft.modelId,
      format: draft.format,
      preset: draft.preset,
      networkParameter,
      networkErrorRetry,
      serverErrorRetry,
      malformedOutputRetry,
      cacheHeartbeatInterval,
      cacheHeartbeatMinimalContext,
    },
  }
}
