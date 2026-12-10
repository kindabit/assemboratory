import type { ReactNode } from 'react'

import { Field, Input, NativeSelect, Separator } from '@/components/ui'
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
  className?: string
}

interface SelectFieldProps extends React.ComponentProps<typeof NativeSelect> {
  label: string
  error?: string
}

function SelectField({ label, error, ...props }: SelectFieldProps) {
  return (
    <Field label={label} error={error}>
      {({ id, describedBy, invalid }) => <NativeSelect id={id} aria-describedby={describedBy} aria-invalid={invalid} {...props} />}
    </Field>
  )
}

interface NumberFieldProps {
  label: string
  value: string
  onChange: (value: string) => void
  disabled?: boolean
  min?: number
  hint?: string
  error?: string
}

function NumberField({ label, value, onChange, disabled, min, hint, error }: NumberFieldProps) {
  return (
    <Field label={label} hint={hint} error={error}>
      {({ id, describedBy, invalid }) => (
        <Input
          id={id}
          type="number"
          step={1}
          min={min}
          inputMode="numeric"
          value={value}
          disabled={disabled}
          aria-invalid={invalid}
          aria-describedby={describedBy}
          onChange={(event) => onChange(event.target.value)}
        />
      )}
    </Field>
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

/** Preset 与 Agent 配置共用的受控字段组：Provider、模型、接口格式、推理强度、网络与重试、缓存保活。 */
export function ProviderConfigurationFields({ providers, value: draft, onChange, errors = {}, disabled = false, className }: ProviderConfigurationFieldsProps) {
  const provider = findProvider(providers, draft.providerId)
  const model = findModel(providers, draft.providerId, draft.modelId)
  const formats = model?.formats ?? []
  const presets = model?.presets ?? []

  const patch = (next: Partial<ProviderConfigurationDraft>) => {
    onChange({ ...draft, ...next })
  }

  const patchNetwork = (key: keyof ProviderConfigurationDraft['networkParameter'], next: string) => {
    onChange({ ...draft, networkParameter: { ...draft.networkParameter, [key]: next } })
  }

  return (
    <div className={cn('grid gap-4', className)}>
      <div className="grid gap-4 sm:grid-cols-2">
        <SelectField
          label="Provider"
          value={draft.providerId}
          disabled={disabled || providers.length === 0}
          error={errors.providerId}
          onChange={(event) => onChange(applyProviderSelection(draft, providers, event.target.value))}
        >
          {providers.length === 0 ? <option value="">暂无可用 Provider</option> : null}
          {provider === undefined && draft.providerId !== '' ? <option value={draft.providerId}>{draft.providerId}（不可用）</option> : null}
          {providers.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </SelectField>

        <SelectField
          label="模型"
          value={draft.modelId}
          disabled={disabled || provider === undefined}
          error={errors.modelId}
          onChange={(event) => onChange(applyModelSelection(draft, providers, event.target.value))}
        >
          {provider?.models.length === 0 ? <option value="">该 Provider 暂无模型</option> : null}
          {model === undefined && draft.modelId !== '' ? <option value={draft.modelId}>{draft.modelId}（不可用）</option> : null}
          {provider?.models.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </SelectField>

        <SelectField
          label="接口格式"
          value={draft.format}
          disabled={disabled || formats.length === 0}
          error={errors.format}
          onChange={(event) => patch({ format: event.target.value as typeof draft.format })}
        >
          {formats.length === 0 ? <option value={draft.format}>{formatLabel(draft.format)}</option> : null}
          {formats.map((format) => (
            <option key={format} value={format}>
              {formatLabel(format)}
            </option>
          ))}
        </SelectField>

        <SelectField
          label="推理强度"
          value={draft.preset}
          disabled={disabled || presets.length === 0}
          error={errors.preset}
          onChange={(event) => patch({ preset: event.target.value as typeof draft.preset })}
        >
          {presets.length === 0 ? <option value={draft.preset}>{presetLabel(draft.preset)}</option> : null}
          {presets.map((preset) => (
            <option key={preset} value={preset}>
              {presetLabel(preset)}
            </option>
          ))}
        </SelectField>
      </div>

      <Separator />

      <Fieldset title="网络超时（毫秒）">
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <NumberField label="连接" min={1} value={draft.networkParameter.connectionTimeout} error={errors.connectionTimeout} disabled={disabled} onChange={(next) => patchNetwork('connectionTimeout', next)} />
          <NumberField label="首个字节" min={1} value={draft.networkParameter.streamingFirstTokenTimeout} error={errors.streamingFirstTokenTimeout} disabled={disabled} onChange={(next) => patchNetwork('streamingFirstTokenTimeout', next)} />
          <NumberField label="SSE 间隔" min={1} value={draft.networkParameter.streamingSseTimeout} error={errors.streamingSseTimeout} disabled={disabled} onChange={(next) => patchNetwork('streamingSseTimeout', next)} />
          <NumberField label="非流式总时限" min={1} value={draft.networkParameter.nonStreamingResponseTimeout} error={errors.nonStreamingResponseTimeout} disabled={disabled} onChange={(next) => patchNetwork('nonStreamingResponseTimeout', next)} />
        </div>
      </Fieldset>

      <Fieldset title="失败重试次数（0 不重试，负数无限重试）">
        <div className="grid gap-3 sm:grid-cols-3">
          <NumberField label="网络错误" value={draft.networkErrorRetry} error={errors.networkErrorRetry} disabled={disabled} onChange={(next) => patch({ networkErrorRetry: next })} />
          <NumberField label="服务端错误（API Key 错误除外）" value={draft.serverErrorRetry} error={errors.serverErrorRetry} disabled={disabled} onChange={(next) => patch({ serverErrorRetry: next })} />
          <NumberField label="模型输出异常" value={draft.malformedOutputRetry} error={errors.malformedOutputRetry} disabled={disabled} onChange={(next) => patch({ malformedOutputRetry: next })} />
        </div>
      </Fieldset>

      <Fieldset title="缓存保活">
        <div className="grid gap-3 sm:grid-cols-2">
          <NumberField label="心跳间隔（分钟，0 关闭）" min={0} value={draft.cacheHeartbeatInterval} error={errors.cacheHeartbeatInterval} disabled={disabled} onChange={(next) => patch({ cacheHeartbeatInterval: next })} />
          <NumberField label="最小上下文（token）" min={0} value={draft.cacheHeartbeatMinimalContext} error={errors.cacheHeartbeatMinimalContext} disabled={disabled} onChange={(next) => patch({ cacheHeartbeatMinimalContext: next })} />
        </div>
        <p className="text-xs leading-relaxed text-muted-foreground">心跳间隔为 0 时关闭。启用后仅在上下文达到最小 token 数时发送保活请求。</p>
      </Fieldset>
    </div>
  )
}
