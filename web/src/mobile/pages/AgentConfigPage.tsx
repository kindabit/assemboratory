import { useId, useState, type FormEvent } from 'react'

import { useToast } from '@/app/toast/toastContext'
import { useWorkspace } from '@/app/workspace/workspaceContext'
import { Notice } from '@/components/ui'
import {
  applyModelSelection,
  applyProviderSelection,
  findModel,
  findProvider,
  formatLabel,
  parseProviderConfiguration,
  presetLabel,
  providerConfigurationToDraft,
  type ProviderConfigurationDraft,
  type ProviderConfigurationErrors,
} from '@/features/presets'
import { configAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { MissingPage } from '@/mobile/components/MissingPage'
import { PageHeader } from '@/mobile/components/PageHeader'
import { PageLoading } from '@/mobile/components/PageState'
import { PickerField } from '@/mobile/components/PickerField'
import { TouchButton } from '@/mobile/components/TouchButton'
import { agentsHref, chatHref, mobileHistory } from '@/mobile/router'
import { useKeyboardOpen } from '@/mobile/viewport'
import type { Agent, Format, Preset, Provider } from '@/types/contract'
import './agent-settings.css'

export default function AgentConfigPage({ agentId }: { agentId: string }) {
  const { agents, providers, initialized } = useWorkspace()
  const agent = agents.find((item) => item.id === agentId)

  if (!initialized) {
    return (
      <div className="m-page">
        <PageLoading label="正在连接服务器…" />
      </div>
    )
  }
  if (agent === undefined) {
    return <MissingPage title="找不到这个 Agent" description="它可能已被删除。" onBack={() => mobileHistory.back(agentsHref())} backLabel="返回" />
  }
  return <AgentConfigForm key={agent.id} agent={agent} providers={providers} />
}

interface NumberFieldProps {
  label: string
  value: string
  onChange(value: string): void
  error?: string
  disabled?: boolean
  min?: number
  /** 允许负数（无限重试），并提供一键切换。 */
  infinite?: boolean
}

/** 整数字段。草稿里保存字符串，提交前由 `parseProviderConfiguration` 统一校验。 */
function NumberField({ label, value, onChange, error, disabled, min, infinite = false }: NumberFieldProps) {
  const id = useId()
  const messageId = `${id}-message`
  const isInfinite = infinite && Number(value) < 0

  return (
    <div className="m-field">
      <label className="m-field__label" htmlFor={id}>
        {label}
      </label>
      <div className="m-number-row">
        <input
          id={id}
          className="m-input"
          type="number"
          step={1}
          min={min}
          // 手机数字键盘通常没有负号；重试次数的“无限”交给旁边的开关。
          inputMode={infinite ? undefined : 'numeric'}
          value={value}
          disabled={disabled}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? messageId : undefined}
          onChange={(event) => onChange(event.currentTarget.value)}
        />
        {infinite ? (
          <button type="button" className="m-chip" aria-label={`${label}：无限重试`} aria-pressed={isInfinite} disabled={disabled} onClick={() => onChange(isInfinite ? '0' : '-1')}>
            无限
          </button>
        ) : null}
      </div>
      {error ? (
        <p id={messageId} className="m-field__message m-field__message--error">
          {error}
        </p>
      ) : null}
    </div>
  )
}

/**
 * 配置单个 Agent 的模型、API Key、网络参数、重试与自动审批；工作目录创建后不可修改。
 *
 * 字段联动与校验复用桌面端的纯函数（`features/presets`），表单本身按手机重写：
 * 下拉框换成底部面板选择，数字字段放大到触控尺寸。
 */
function AgentConfigForm({ agent, providers }: { agent: Agent; providers: readonly Provider[] }) {
  const { workspace } = useWorkspace()
  const { notify } = useToast()
  const keyboardOpen = useKeyboardOpen()
  const [draft, setDraft] = useState(() => providerConfigurationToDraft(agent))
  const [errors, setErrors] = useState<ProviderConfigurationErrors>({})
  const [key, setKey] = useState('')
  const [autoMode, setAutoMode] = useState(agent.autoMode)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const locked = agent.actorRunning || agent.archived
  const disabled = saving || locked
  const provider = findProvider(providers, draft.providerId)
  const model = findModel(providers, draft.providerId, draft.modelId)
  const formats = model?.formats ?? []
  const presets = model?.presets ?? []

  const back = () => mobileHistory.back(chatHref(agent.id))
  const patch = (next: Partial<ProviderConfigurationDraft>) => setDraft((current) => ({ ...current, ...next }))
  const patchNetwork = (field: keyof ProviderConfigurationDraft['networkParameter'], value: string) =>
    setDraft((current) => ({ ...current, networkParameter: { ...current.networkParameter, [field]: value } }))

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (saving || locked) {
      return
    }
    const parsed = parseProviderConfiguration(draft, providers)
    if (!parsed.ok) {
      setErrors(parsed.errors)
      return
    }
    setSaving(true)
    setError(null)
    setErrors({})
    try {
      workspace.upsertAgent(await configAgent(agent.id, { ...parsed.value, key: key.trim() || null, autoMode }))
      notify('配置已保存')
      back()
    } catch (cause) {
      setError(errorMessage(cause))
      setSaving(false)
    }
  }

  return (
    <form className="m-page" onSubmit={(event) => void save(event)} noValidate>
      <PageHeader title="配置 Agent" subtitle={agent.name} compact={keyboardOpen} onBack={back} backLabel="返回" />

      <div className="m-page__body m-page__body--padded">
        <div className="m-info-card">
          <span>当前工作目录</span>
          <code>{agent.cwd}</code>
        </div>
        {locked ? <Notice tone="info">运行中或已归档的 Agent 不能修改配置。</Notice> : null}

        <PickerField
          label="Provider"
          value={draft.providerId}
          options={providers.map((item) => ({ value: item.id, label: item.name }))}
          error={errors.providerId}
          disabled={disabled}
          emptyText="暂无可用 Provider"
          onChange={(id) => setDraft((current) => applyProviderSelection(current, providers, id))}
        />
        <PickerField
          label="模型"
          value={draft.modelId}
          options={(provider?.models ?? []).map((item) => ({ value: item.id, label: item.name, description: item.id }))}
          error={errors.modelId}
          disabled={disabled || provider === undefined}
          emptyText={provider === undefined ? '请先选择 Provider' : '该 Provider 暂无模型'}
          onChange={(id) => setDraft((current) => applyModelSelection(current, providers, id))}
        />
        <PickerField
          label="接口格式"
          value={draft.format}
          options={formats.map((item) => ({ value: item, label: formatLabel(item) }))}
          error={errors.format}
          disabled={disabled || formats.length === 0}
          emptyText={formatLabel(draft.format)}
          onChange={(value) => patch({ format: value as Format })}
        />
        <PickerField
          label="推理强度"
          value={draft.preset}
          options={presets.map((item) => ({ value: item, label: presetLabel(item) }))}
          error={errors.preset}
          disabled={disabled || presets.length === 0}
          emptyText={presetLabel(draft.preset)}
          onChange={(value) => patch({ preset: value as Preset })}
        />

        <label className="m-field">
          <span className="m-field__label">更新 API Key（留空则保留）</span>
          <input className="m-input" type="password" autoComplete="off" value={key} disabled={disabled} onChange={(event) => setKey(event.currentTarget.value)} />
        </label>

        <div className="m-field">
          <label className="m-check">
            <input type="checkbox" checked={autoMode} disabled={disabled} onChange={(event) => setAutoMode(event.currentTarget.checked)} />
            <span>
              <span>自动批准全部工具审批</span>
              <small>仅影响审批，不会跳过需要用户回答的问题。</small>
            </span>
          </label>
        </div>

        <section className="m-form-section">
          <h2>网络超时（毫秒）</h2>
          <div className="m-number-grid">
            <NumberField label="连接" min={1} value={draft.networkParameter.connectionTimeout} error={errors.connectionTimeout} disabled={disabled} onChange={(value) => patchNetwork('connectionTimeout', value)} />
            <NumberField label="首个字节" min={1} value={draft.networkParameter.streamingFirstTokenTimeout} error={errors.streamingFirstTokenTimeout} disabled={disabled} onChange={(value) => patchNetwork('streamingFirstTokenTimeout', value)} />
            <NumberField label="SSE 间隔" min={1} value={draft.networkParameter.streamingSseTimeout} error={errors.streamingSseTimeout} disabled={disabled} onChange={(value) => patchNetwork('streamingSseTimeout', value)} />
            <NumberField label="非流式总时限" min={1} value={draft.networkParameter.nonStreamingResponseTimeout} error={errors.nonStreamingResponseTimeout} disabled={disabled} onChange={(value) => patchNetwork('nonStreamingResponseTimeout', value)} />
          </div>
        </section>

        <section className="m-form-section">
          <h2>失败重试次数</h2>
          <p className="m-form-section__hint">0 不重试，负数无限重试。</p>
          <NumberField label="网络错误" infinite value={draft.networkErrorRetry} error={errors.networkErrorRetry} disabled={disabled} onChange={(value) => patch({ networkErrorRetry: value })} />
          <NumberField label="服务端错误（API Key 错误除外）" infinite value={draft.serverErrorRetry} error={errors.serverErrorRetry} disabled={disabled} onChange={(value) => patch({ serverErrorRetry: value })} />
          <NumberField label="模型输出异常" infinite value={draft.malformedOutputRetry} error={errors.malformedOutputRetry} disabled={disabled} onChange={(value) => patch({ malformedOutputRetry: value })} />
        </section>

        <section className="m-form-section">
          <h2>缓存保活</h2>
          <NumberField label="心跳间隔（分钟，0 关闭）" min={0} value={draft.cacheHeartbeatInterval} error={errors.cacheHeartbeatInterval} disabled={disabled} onChange={(value) => patch({ cacheHeartbeatInterval: value })} />
          <NumberField label="最小上下文（token）" min={0} value={draft.cacheHeartbeatMinimalContext} error={errors.cacheHeartbeatMinimalContext} disabled={disabled} onChange={(value) => patch({ cacheHeartbeatMinimalContext: value })} />
          <p className="m-form-section__hint">心跳间隔为 0 时关闭。启用后仅在上下文达到最小 token 数时发送保活请求。</p>
        </section>

        {error !== null ? <Notice>{error}</Notice> : null}
      </div>

      <div className="m-bottom-bar">
        <TouchButton variant="ghost" disabled={saving} onClick={back}>
          取消
        </TouchButton>
        <TouchButton type="submit" variant="primary" loading={saving} disabled={locked}>
          保存配置
        </TouchButton>
      </div>
    </form>
  )
}
