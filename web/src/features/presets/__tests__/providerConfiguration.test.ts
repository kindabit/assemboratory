import { describe, expect, it } from 'vitest'

import type { AgentPreset, Provider } from '@/types/contract'

import {
  CACHE_HEARTBEAT_DURATION_ERROR,
  MILLISECONDS_PER_HOUR,
  cacheHeartbeatDeadline,
  cacheHeartbeatDeadlineForSave,
  cacheHeartbeatValidationError,
  remainingCacheHeartbeatHours,
} from '../cacheHeartbeat'
import {
  DEFAULT_PROVIDER_CONFIGURATION_DRAFT,
  applyModelSelection,
  applyProviderSelection,
  emptyProviderConfigurationDraft,
  parseProviderConfiguration,
  presetLabel,
  providerConfigurationToDraft,
} from '../providerConfiguration'

const providers: Provider[] = [
  {
    id: 'provider-a',
    name: 'Provider A',
    models: [
      {
        id: 'model-a1',
        name: 'Model A1',
        formats: ['OpenAIChatCompletions'],
        presets: ['Off', 'Medium'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 128_000,
      },
      {
        id: 'model-a2',
        name: 'Model A2',
        formats: ['OpenAIChatCompletions'],
        presets: ['High', 'Max'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 64_000,
      },
    ],
  },
  {
    id: 'provider-b',
    name: 'Provider B',
    models: [
      {
        id: 'model-b1',
        name: 'Model B1',
        formats: ['OpenAIChatCompletions'],
        presets: ['Low'],
        inputModalities: ['Text'],
        outputModalities: ['Text'],
        contextLimit: 32_000,
      },
    ],
  },
]

const preset: AgentPreset = {
  name: '审查',
  description: 'description',
  providerId: 'provider-a',
  modelId: 'model-a1',
  format: 'OpenAIChatCompletions',
  preset: 'Medium',
  networkParameter: {
    connectionTimeout: 10_000,
    streamingFirstTokenTimeout: 20_000,
    streamingSseTimeout: 30_000,
    nonStreamingResponseTimeout: 40_000,
  },
  networkErrorRetry: -1,
  serverErrorRetry: 2,
  malformedOutputRetry: 0,
  cacheHeartbeatInterval: 15,
  cacheHeartbeatMinimalContext: 1_024,
}

describe('provider configuration', () => {
  it('provides stable defaults', () => {
    expect(DEFAULT_PROVIDER_CONFIGURATION_DRAFT.networkParameter).toEqual({
      connectionTimeout: '30000',
      streamingFirstTokenTimeout: '180000',
      streamingSseTimeout: '30000',
      nonStreamingResponseTimeout: '120000',
    })
    expect(DEFAULT_PROVIDER_CONFIGURATION_DRAFT.preset).toBe('Medium')
    expect(emptyProviderConfigurationDraft()).not.toBe(
      DEFAULT_PROVIDER_CONFIGURATION_DRAFT,
    )
  })

  it('round-trips numeric preset fields through the draft', () => {
    const draft = providerConfigurationToDraft(preset)
    expect(draft.networkParameter.connectionTimeout).toBe('10000')
    expect(draft.networkErrorRetry).toBe('-1')
    expect(draft.cacheHeartbeatMinimalContext).toBe('1024')

    const parsed = parseProviderConfiguration(draft, providers)
    expect(parsed.ok).toBe(true)
    if (parsed.ok) {
      expect(parsed.value.providerId).toBe('provider-a')
      expect(parsed.value.networkParameter).toEqual(preset.networkParameter)
      expect(parsed.value.networkErrorRetry).toBe(-1)
      expect(parsed.value.cacheHeartbeatInterval).toBe(15)
    }
  })

  it('selects the first model and clamps format/preset when provider changes', () => {
    const switched = applyProviderSelection(
      { ...providerConfigurationToDraft(preset), preset: 'Max' },
      providers,
      'provider-b',
    )
    expect(switched.providerId).toBe('provider-b')
    expect(switched.modelId).toBe('model-b1')
    expect(switched.format).toBe('OpenAIChatCompletions')
    expect(switched.preset).toBe('Low')
  })

  it('keeps a valid preset and falls back when model changes', () => {
    const initial = providerConfigurationToDraft(preset)
    expect(applyModelSelection(initial, providers, 'model-a2').preset).toBe(
      'High',
    )
    const high = { ...initial, preset: 'High' as const }
    expect(applyModelSelection(high, providers, 'model-a2').preset).toBe('High')
    expect(applyModelSelection(high, providers, 'model-a1').preset).toBe('Off')
  })

  it('reports provider/model/format/preset errors', () => {
    const draft = {
      ...emptyProviderConfigurationDraft(),
      providerId: 'missing',
      modelId: 'missing',
    }
    const result = parseProviderConfiguration(draft, providers)
    expect(result.ok).toBe(false)
    if (!result.ok) {
      expect(result.errors.providerId).toContain('不可用')
      expect(result.errors.modelId).toContain('当前 Provider')
    }

    const wrongModel = {
      ...providerConfigurationToDraft(preset),
      modelId: 'model-b1',
    }
    const wrongModelResult = parseProviderConfiguration(wrongModel, providers)
    expect(wrongModelResult.ok).toBe(false)
    if (!wrongModelResult.ok) {
      expect(wrongModelResult.errors.modelId).toContain('不属于')
    }

    const wrongPreset = {
      ...providerConfigurationToDraft(preset),
      preset: 'Max' as const,
    }
    const wrongPresetResult = parseProviderConfiguration(wrongPreset, providers)
    expect(wrongPresetResult.ok).toBe(false)
    if (!wrongPresetResult.ok) {
      expect(wrongPresetResult.errors.preset).toContain('不支持')
    }
  })

  it('validates timeouts, retries and cache heartbeat bounds', () => {
    const draft = providerConfigurationToDraft(preset)
    const result = parseProviderConfiguration(
      {
        ...draft,
        networkParameter: {
          ...draft.networkParameter,
          connectionTimeout: '0',
          streamingSseTimeout: '1.5',
        },
        networkErrorRetry: '-2',
        serverErrorRetry: '-1',
        malformedOutputRetry: '',
        cacheHeartbeatInterval: '-1',
        cacheHeartbeatMinimalContext: '-5',
      },
      providers,
    )
    expect(result.ok).toBe(false)
    if (!result.ok) {
      expect(result.errors.connectionTimeout).toContain('大于 0')
      expect(result.errors.streamingSseTimeout).toContain('整数')
      expect(result.errors.malformedOutputRetry).toContain('不能为空')
      expect(result.errors.cacheHeartbeatInterval).toContain('不能小于 0')
      expect(result.errors.cacheHeartbeatMinimalContext).toContain('不能小于 0')
      expect(result.errors.networkErrorRetry).toBeUndefined()
      expect(result.errors.serverErrorRetry).toBeUndefined()
    }
  })

  it('requires a provider and model', () => {
    const result = parseProviderConfiguration(
      emptyProviderConfigurationDraft(),
      providers,
    )
    expect(result.ok).toBe(false)
    if (!result.ok) {
      expect(result.errors.providerId).toBe('请选择 Provider')
      expect(result.errors.modelId).toBe('请选择模型')
    }
  })

  it('labels presets', () => {
    expect(presetLabel('Off')).toBe('关闭推理')
    expect(presetLabel('Max')).toBe('最高')
  })
})

describe('cache heartbeat pure functions', () => {
  const now = 1_700_000_000_000

  it('converts hours to an absolute deadline', () => {
    expect(cacheHeartbeatDeadline('', now)).toBeNull()
    expect(cacheHeartbeatDeadline('0', now)).toBeNull()
    expect(cacheHeartbeatDeadline('1', now)).toBe(now + MILLISECONDS_PER_HOUR)
    expect(cacheHeartbeatDeadline('0.5', now)).toBe(
      now + MILLISECONDS_PER_HOUR / 2,
    )
  })

  it('rejects invalid durations', () => {
    expect(() => cacheHeartbeatDeadline('-1', now)).toThrow(
      CACHE_HEARTBEAT_DURATION_ERROR,
    )
    expect(() => cacheHeartbeatDeadline('abc', now)).toThrow(
      CACHE_HEARTBEAT_DURATION_ERROR,
    )
    expect(() =>
      cacheHeartbeatDeadline(String(Number.MAX_SAFE_INTEGER), now),
    ).toThrow(CACHE_HEARTBEAT_DURATION_ERROR)
  })

  it('formats remaining hours without trailing zeros', () => {
    expect(remainingCacheHeartbeatHours(null, now)).toBeNull()
    expect(
      remainingCacheHeartbeatHours(now + MILLISECONDS_PER_HOUR, now),
    ).toBe('1')
    expect(
      remainingCacheHeartbeatHours(
        now + MILLISECONDS_PER_HOUR * 1.5,
        now,
      ),
    ).toBe('1.5')
    expect(remainingCacheHeartbeatHours(now, now)).toBeNull()
    expect(remainingCacheHeartbeatHours(now - 1, now)).toBeNull()
  })

  it('preserves an untouched deadline to avoid extending it', () => {
    const oldDeadline = now + MILLISECONDS_PER_HOUR * 3
    const initial = '3'
    expect(
      cacheHeartbeatDeadlineForSave(initial, initial, oldDeadline, now),
    ).toBe(oldDeadline)
    expect(
      cacheHeartbeatDeadlineForSave('4', initial, oldDeadline, now),
    ).toBe(now + MILLISECONDS_PER_HOUR * 4)
  })

  it('validates preset heartbeat fields', () => {
    expect(cacheHeartbeatValidationError(0, 0)).toBeNull()
    expect(cacheHeartbeatValidationError(-1, 0)).toContain('心跳间隔')
    expect(cacheHeartbeatValidationError(0, -1)).toContain('最小上下文')
  })
})
