import { useState, type FormEvent } from 'react'

import { useToast } from '@/app/toast/toastContext'
import { useWorkspace } from '@/app/workspace/workspaceContext'
import { Notice } from '@/components/ui'
import { cacheHeartbeatDeadlineForSave, remainingCacheHeartbeatHours } from '@/features/presets'
import { toggleCacheHeartbeat } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { MissingPage } from '@/mobile/components/MissingPage'
import { PageHeader } from '@/mobile/components/PageHeader'
import { PageLoading } from '@/mobile/components/PageState'
import { TouchButton } from '@/mobile/components/TouchButton'
import { agentConfigHref, agentsHref, chatHref, mobileHistory, useMobileNavigate } from '@/mobile/router'
import { useKeyboardOpen } from '@/mobile/viewport'
import type { Agent } from '@/types/contract'
import './agent-settings.css'

/** 常用的保活时长；点按后填入输入框，仍可继续修改。 */
const QUICK_HOURS: ReadonlyArray<{ label: string; value: string }> = [
  { label: '关闭', value: '0' },
  { label: '1 小时', value: '1' },
  { label: '6 小时', value: '6' },
  { label: '24 小时', value: '24' },
]

export default function CacheHeartbeatPage({ agentId }: { agentId: string }) {
  const { agents, initialized } = useWorkspace()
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
  return <CacheHeartbeatForm key={agent.id} agent={agent} />
}

/** 把剩余小时数四舍五入到一位小数，作为输入框的初值；不是有限数值时原样返回。 */
function roundHours(raw: string): string {
  const hours = Number(raw)
  return raw !== '' && Number.isFinite(hours) ? String(Math.round(hours * 10) / 10) : raw
}

/** 当前状态的一句话描述。 */
function describeStatus(deadline: number | null, hours: string): string {
  if (deadline === null) {
    return '未设置'
  }
  const remaining = Number(hours)
  if (!Number.isFinite(remaining)) {
    return '已设置'
  }
  return remaining < 1 ? `已设置，剩余约 ${Math.max(1, Math.round(remaining * 60))} 分钟` : `已设置，剩余约 ${Math.round(remaining * 10) / 10} 小时`
}

/**
 * 设置缓存保活的截止时间。
 *
 * 没有修改输入框时保留原来的截止时间，避免一次普通操作意外延长保活；
 * 换算逻辑复用桌面端的纯函数（`features/presets`）。
 */
function CacheHeartbeatForm({ agent }: { agent: Agent }) {
  const { workspace } = useWorkspace()
  const { notify } = useToast()
  const navigate = useMobileNavigate()
  const keyboardOpen = useKeyboardOpen()
  const [initial] = useState(() => {
    // 精确的剩余小时数有九位小数，输入框里只显示一位；比较“是否修改过”时也用这个显示值。
    const remaining = remainingCacheHeartbeatHours(agent.maxCacheHeartbeatTime, Date.now()) ?? ''
    return { value: roundHours(remaining), deadline: agent.maxCacheHeartbeatTime }
  })
  const [hours, setHours] = useState(initial.value)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const locked = agent.archived
  const disabled = saving || locked
  const back = () => mobileHistory.back(chatHref(agent.id))

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (saving || locked) {
      return
    }
    setSaving(true)
    setError(null)
    try {
      const deadline = cacheHeartbeatDeadlineForSave(hours, initial.value, initial.deadline, Date.now())
      workspace.upsertAgent(await toggleCacheHeartbeat(agent.id, deadline))
      notify(deadline === null ? '缓存保活已关闭' : '缓存保活已更新')
      back()
    } catch (cause) {
      setError(errorMessage(cause))
      setSaving(false)
    }
  }

  return (
    <form className="m-page" onSubmit={(event) => void save(event)} noValidate>
      <PageHeader title="缓存保活" subtitle={agent.name} compact={keyboardOpen} onBack={back} backLabel="返回" />

      <div className="m-page__body m-page__body--padded">
        <div className="m-info-card">
          <span>当前状态</span>
          <code>{describeStatus(initial.deadline, initial.value)}</code>
        </div>
        {locked ? <Notice tone="info">已归档的 Agent 不能修改缓存保活。</Notice> : null}

        <label className="m-field">
          <span className="m-field__label">保活时长（小时，留空或 0 关闭）</span>
          <input className="m-input" type="number" min="0" step="any" inputMode="decimal" value={hours} disabled={disabled} onChange={(event) => setHours(event.currentTarget.value)} />
        </label>

        <div className="m-chips" role="group" aria-label="常用时长">
          {QUICK_HOURS.map((option) => (
            <button key={option.value} type="button" className="m-chip" aria-pressed={hours.trim() === option.value} disabled={disabled} onClick={() => setHours(option.value)}>
              {option.label}
            </button>
          ))}
        </div>

        <p className="m-form-section__hint">
          心跳间隔为 {agent.cacheHeartbeatInterval} 分钟，最小上下文为 {agent.cacheHeartbeatMinimalContext} tokens；
          <button type="button" className="m-link" onClick={() => navigate(agentConfigHref(agent.id))}>
            可在 Agent 配置中修改
          </button>
          。
        </p>

        {error !== null ? <Notice>{error}</Notice> : null}
      </div>

      <div className="m-bottom-bar">
        <TouchButton variant="ghost" disabled={saving} onClick={back}>
          取消
        </TouchButton>
        <TouchButton type="submit" variant="primary" loading={saving} disabled={locked}>
          保存保活设置
        </TouchButton>
      </div>
    </form>
  )
}
