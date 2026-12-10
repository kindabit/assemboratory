import { useEffect, useId } from 'react'
import type { ReactNode } from 'react'

import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'
import { Separator } from '@/components/ui/separator'
import { cn } from '@/lib/utils'
import type { Provider } from '@/types/contract'

import {
  applyModelSelection,
  applyProviderSelection,
  findModel,
  findProvider,
  formatLabel,
  presetLabel,
  type ProviderConfigurationDraft,
  type ProviderConfigurationErrors,
} from './providerConfiguration'

export interface ProviderConfigurationFieldsProps {
  /** 当前可用 Provider 元数据，通常来自 `listProviders()`。 */
  providers: readonly Provider[]
  /** 受控草稿；数字字段是字符串，提交前请调用 `parseProviderConfiguration`。 */
  value: ProviderConfigurationDraft
  /** 任一字段变化时触发，始终返回新的草稿对象。 */
  onChange: (value: ProviderConfigurationDraft) => void
  /** `parseProviderConfiguration` 返回的字段错误。 */
  errors?: ProviderConfigurationErrors
  disabled?: boolean
  /** Agent 配置也可以关闭缓存保活区块，默认显示。 */
  showCacheHeartbeat?: boolean
  /** 稳定 id 前缀，便于外部 label/aria 关联；默认使用 React useId。 */
  idPrefix?: string
  className?: string
}

interface NumberFieldProps {
  id: string
  label: string
  value: string
  onChange: (value: string) => void
  disabled?: boolean
  min?: number
  hint?: string
  error?: string
  className?: string
}

function NumberField({
  id,
  label,
  value,
  onChange,
  disabled,
  min,
  hint,
  error,
  className,
}: NumberFieldProps) {
  const messageId = `${id}-message`
  return (
    <div className={cn('grid gap-1.5', className)}>
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type="number"
        step={1}
        min={min}
        inputMode="numeric"
        value={value}
        disabled={disabled}
        aria-invalid={error !== undefined}
        aria-describedby={error !== undefined || hint ? messageId : undefined}
        onChange={(event) => onChange(event.target.value)}
      />
      {error ? (
        <p id={messageId} className="text-xs text-destructive">
          {error}
        </p>
      ) : hint ? (
        <p id={messageId} className="text-xs text-muted-foreground">
          {hint}
        </p>
      ) : null}
    </div>
  )
}

function Fieldset({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="grid gap-3 rounded-lg border p-4">
      <legend className="px-1 text-sm font-medium">{title}</legend>
      {children}
    </fieldset>
  )
}

export function ProviderConfigurationFields({
  providers,
  value: draft,
  onChange,
  errors = {},
  disabled = false,
  showCacheHeartbeat = true,
  idPrefix,
  className,
}: ProviderConfigurationFieldsProps) {
  const generatedId = useId()
  const prefix = idPrefix ?? generatedId
  const id = (name: string) => `${prefix}-${name}`

  // 首次拿到 Provider 元数据或模型缺失时补齐选择，避免出现“有 Provider 但无法提交”的空模型。
  useEffect(() => {
    if (disabled || providers.length === 0) {
      return
    }
    if (draft.providerId === '') {
      onChange(applyProviderSelection(draft, providers, providers[0].id))
      return
    }
    if (draft.modelId === '') {
      const provider = findProvider(providers, draft.providerId)
      if (provider !== undefined && provider.models.length > 0) {
        onChange(applyProviderSelection(draft, providers, draft.providerId))
      }
    }
  }, [disabled, providers, draft, onChange])

  const provider = findProvider(providers, draft.providerId)
  const model = findModel(providers, draft.providerId, draft.modelId)
  const formats = model?.formats ?? []
  const presets = model?.presets ?? []

  const patch = (next: Partial<ProviderConfigurationDraft>) => {
    onChange({ ...draft, ...next })
  }

  const patchNetwork = (
    key: keyof ProviderConfigurationDraft['networkParameter'],
    next: string,
  ) => {
    onChange({
      ...draft,
      networkParameter: { ...draft.networkParameter, [key]: next },
    })
  }

  return (
    <div className={cn('grid gap-4', className)}>
      <div className="grid gap-4 sm:grid-cols-2">
        <div className="grid gap-1.5">
          <Label htmlFor={id('provider')}>Provider</Label>
          <NativeSelect
            id={id('provider')}
            value={draft.providerId}
            disabled={disabled || providers.length === 0}
            aria-invalid={errors.providerId !== undefined}
            onChange={(event) =>
              onChange(
                applyProviderSelection(draft, providers, event.target.value),
              )
            }
          >
            {providers.length === 0 ? (
              <option value="">暂无可用 Provider</option>
            ) : null}
            {provider === undefined && draft.providerId !== '' ? (
              <option value={draft.providerId}>
                {draft.providerId}（不可用）
              </option>
            ) : null}
            {providers.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </NativeSelect>
          {errors.providerId ? (
            <p className="text-xs text-destructive">{errors.providerId}</p>
          ) : null}
        </div>

        <div className="grid gap-1.5">
          <Label htmlFor={id('model')}>模型</Label>
          <NativeSelect
            id={id('model')}
            value={draft.modelId}
            disabled={disabled || provider === undefined}
            aria-invalid={errors.modelId !== undefined}
            onChange={(event) =>
              onChange(
                applyModelSelection(draft, providers, event.target.value),
              )
            }
          >
            {provider?.models.length === 0 ? (
              <option value="">该 Provider 暂无模型</option>
            ) : null}
            {model === undefined && draft.modelId !== '' ? (
              <option value={draft.modelId}>{draft.modelId}（不可用）</option>
            ) : null}
            {provider?.models.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </NativeSelect>
          {errors.modelId ? (
            <p className="text-xs text-destructive">{errors.modelId}</p>
          ) : null}
        </div>

        <div className="grid gap-1.5">
          <Label htmlFor={id('format')}>接口格式</Label>
          <NativeSelect
            id={id('format')}
            value={draft.format}
            disabled={disabled || formats.length === 0}
            aria-invalid={errors.format !== undefined}
            onChange={(event) =>
              patch({ format: event.target.value as typeof draft.format })
            }
          >
            {formats.length === 0 ? (
              <option value={draft.format}>{formatLabel(draft.format)}</option>
            ) : null}
            {formats.map((format) => (
              <option key={format} value={format}>
                {formatLabel(format)}
              </option>
            ))}
          </NativeSelect>
          {errors.format ? (
            <p className="text-xs text-destructive">{errors.format}</p>
          ) : null}
        </div>

        <div className="grid gap-1.5">
          <Label htmlFor={id('preset')}>推理强度</Label>
          <NativeSelect
            id={id('preset')}
            value={draft.preset}
            disabled={disabled || presets.length === 0}
            aria-invalid={errors.preset !== undefined}
            onChange={(event) =>
              patch({ preset: event.target.value as typeof draft.preset })
            }
          >
            {presets.length === 0 ? (
              <option value={draft.preset}>{presetLabel(draft.preset)}</option>
            ) : null}
            {presets.map((preset) => (
              <option key={preset} value={preset}>
                {presetLabel(preset)}
              </option>
            ))}
          </NativeSelect>
          {errors.preset ? (
            <p className="text-xs text-destructive">{errors.preset}</p>
          ) : null}
        </div>
      </div>

      <Separator />

      <Fieldset title="网络超时（毫秒）">
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <NumberField
            id={id('connection-timeout')}
            label="连接"
            min={1}
            value={draft.networkParameter.connectionTimeout}
            error={errors.connectionTimeout}
            disabled={disabled}
            onChange={(next) => patchNetwork('connectionTimeout', next)}
          />
          <NumberField
            id={id('first-token-timeout')}
            label="首个字节"
            min={1}
            value={draft.networkParameter.streamingFirstTokenTimeout}
            error={errors.streamingFirstTokenTimeout}
            disabled={disabled}
            onChange={(next) =>
              patchNetwork('streamingFirstTokenTimeout', next)
            }
          />
          <NumberField
            id={id('sse-timeout')}
            label="SSE 间隔"
            min={1}
            value={draft.networkParameter.streamingSseTimeout}
            error={errors.streamingSseTimeout}
            disabled={disabled}
            onChange={(next) => patchNetwork('streamingSseTimeout', next)}
          />
          <NumberField
            id={id('non-streaming-timeout')}
            label="非流式总时限"
            min={1}
            value={draft.networkParameter.nonStreamingResponseTimeout}
            error={errors.nonStreamingResponseTimeout}
            disabled={disabled}
            onChange={(next) =>
              patchNetwork('nonStreamingResponseTimeout', next)
            }
          />
        </div>
      </Fieldset>

      <Fieldset title="失败重试次数（0 不重试，负数无限重试）">
        <div className="grid gap-3 sm:grid-cols-3">
          <NumberField
            id={id('network-retry')}
            label="网络错误"
            value={draft.networkErrorRetry}
            error={errors.networkErrorRetry}
            disabled={disabled}
            onChange={(next) => patch({ networkErrorRetry: next })}
          />
          <NumberField
            id={id('server-retry')}
            label="服务端错误（API Key 错误除外）"
            value={draft.serverErrorRetry}
            error={errors.serverErrorRetry}
            disabled={disabled}
            onChange={(next) => patch({ serverErrorRetry: next })}
          />
          <NumberField
            id={id('malformed-output-retry')}
            label="模型输出异常"
            value={draft.malformedOutputRetry}
            error={errors.malformedOutputRetry}
            disabled={disabled}
            onChange={(next) => patch({ malformedOutputRetry: next })}
          />
        </div>
      </Fieldset>

      {showCacheHeartbeat ? (
        <Fieldset title="缓存保活">
          <div className="grid gap-3 sm:grid-cols-2">
            <NumberField
              id={id('cache-heartbeat-interval')}
              label="心跳间隔（分钟，0 关闭）"
              min={0}
              value={draft.cacheHeartbeatInterval}
              error={errors.cacheHeartbeatInterval}
              disabled={disabled}
              onChange={(next) => patch({ cacheHeartbeatInterval: next })}
            />
            <NumberField
              id={id('cache-heartbeat-minimal-context')}
              label="最小上下文（token）"
              min={0}
              value={draft.cacheHeartbeatMinimalContext}
              error={errors.cacheHeartbeatMinimalContext}
              disabled={disabled}
              onChange={(next) =>
                patch({ cacheHeartbeatMinimalContext: next })
              }
            />
          </div>
          <p className="text-xs text-muted-foreground">
            心跳间隔为 0 时关闭。启用后仅在上下文达到最小 token 数时发送保活请求。
          </p>
        </Fieldset>
      ) : null}
    </div>
  )
}
