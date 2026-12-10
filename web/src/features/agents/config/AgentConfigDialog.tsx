import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { configAgent, toggleCacheHeartbeat } from '@/lib/api'
import { cacheHeartbeatDeadlineForSave, parseProviderConfiguration, ProviderConfigurationFields, providerConfigurationToDraft, remainingCacheHeartbeatHours, type ProviderConfigurationErrors } from '@/features/presets'
import type { Agent, Provider } from '@/types/contract'
import './agent-config.css'

interface AgentConfigDialogProps {
  agent: Agent
  providers: readonly Provider[]
  open: boolean
  onOpenChange(open: boolean): void
  onSaved(agent: Agent): void
}

export function AgentConfigDialog({ agent, providers, open, onOpenChange, onSaved }: AgentConfigDialogProps) {
  return <Dialog open={open} onOpenChange={onOpenChange}><DialogContent className="max-w-3xl">
    <DialogHeader><DialogTitle>配置 Agent</DialogTitle><DialogDescription>{agent.name} · 工作目录创建后不可修改</DialogDescription></DialogHeader>
    {open && <AgentConfigForm agent={agent} providers={providers} onSaved={onSaved} onOpenChange={onOpenChange} />}
  </DialogContent></Dialog>
}

function AgentConfigForm({ agent, providers, onSaved, onOpenChange }: Omit<AgentConfigDialogProps, 'open'>) {
  const [draft, setDraft] = useState(() => providerConfigurationToDraft(agent))
  const [errors, setErrors] = useState<ProviderConfigurationErrors>({})
  const [key, setKey] = useState('')
  const [autoMode, setAutoMode] = useState(agent.autoMode)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const disabled = saving || agent.actorRunning || agent.archived

  async function save(event: React.SubmitEvent) {
    event.preventDefault()
    const parsed = parseProviderConfiguration(draft, providers)
    if (!parsed.ok) { setErrors(parsed.errors); return }
    setSaving(true); setError(''); setErrors({})
    try {
      const saved = await configAgent(agent.id, { ...parsed.value, key: key.trim() || null, autoMode })
      onSaved(saved); onOpenChange(false)
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)) }
    finally { setSaving(false) }
  }

  return <form onSubmit={(event) => void save(event)} className="agent-config-form">
    <DialogBody className="agent-config-body">
      <div className="agent-config-cwd"><span>当前工作目录</span><code>{agent.cwd}</code></div>
      {(agent.actorRunning || agent.archived) && <p className="agent-config-note">运行中或已归档的 Agent 不能修改配置。</p>}
      <ProviderConfigurationFields providers={providers} value={draft} onChange={setDraft} errors={errors} disabled={disabled} />
      <div className="grid gap-2"><Label htmlFor="agent-key">更新 API Key（留空则保留）</Label><Input id="agent-key" type="password" autoComplete="off" value={key} disabled={disabled} onChange={(event) => setKey(event.target.value)} /></div>
      <label className="agent-config-auto"><Checkbox checked={autoMode} disabled={disabled} onCheckedChange={(value) => setAutoMode(value === true)} /><span><strong>自动批准全部工具审批</strong><small>仅影响审批，不会跳过需要用户回答的问题。</small></span></label>
      {error && <p className="agent-config-error" role="alert">{error}</p>}
    </DialogBody>
    <DialogFooter><Button variant="ghost" disabled={saving} onClick={() => onOpenChange(false)}>取消</Button><Button type="submit" disabled={disabled}>{saving ? '保存中…' : '保存配置'}</Button></DialogFooter>
  </form>
}

export function CacheHeartbeatDialog({ agent, open, onOpenChange, onSaved }: Omit<AgentConfigDialogProps, 'providers'>) {
  return <Dialog open={open} onOpenChange={onOpenChange}><DialogContent>
    <DialogHeader><DialogTitle>缓存保活</DialogTitle><DialogDescription>{agent.name} · 设置保活截止时间，未修改时保留原截止时间</DialogDescription></DialogHeader>
    {open && <CacheHeartbeatForm agent={agent} onSaved={onSaved} onOpenChange={onOpenChange} />}
  </DialogContent></Dialog>
}

function CacheHeartbeatForm({ agent, onSaved, onOpenChange }: Omit<AgentConfigDialogProps, 'providers' | 'open'>) {
  const [initial] = useState(() => ({ value: remainingCacheHeartbeatHours(agent.maxCacheHeartbeatTime, Date.now()) ?? '', deadline: agent.maxCacheHeartbeatTime }))
  const [hours, setHours] = useState(initial.value)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  async function save(event: React.SubmitEvent) {
    event.preventDefault(); setSaving(true); setError('')
    try {
      const deadline = cacheHeartbeatDeadlineForSave(hours, initial.value, initial.deadline, Date.now())
      onSaved(await toggleCacheHeartbeat(agent.id, deadline)); onOpenChange(false)
    } catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)) }
    finally { setSaving(false) }
  }
  return <form onSubmit={(event) => void save(event)}>
    <DialogBody className="grid gap-4">
      <div className="grid gap-2"><Label htmlFor="heartbeat-hours">保活时长（小时，留空或 0 关闭）</Label><Input id="heartbeat-hours" type="number" min="0" step="any" value={hours} disabled={saving || agent.archived} onChange={(event) => setHours(event.target.value)} /></div>
      <p className="agent-config-note">心跳间隔为 {agent.cacheHeartbeatInterval} 分钟，最小上下文为 {agent.cacheHeartbeatMinimalContext} tokens；可在 Agent 配置中修改。</p>
      {error && <p className="agent-config-error" role="alert">{error}</p>}
    </DialogBody>
    <DialogFooter><Button variant="ghost" disabled={saving} onClick={() => onOpenChange(false)}>取消</Button><Button type="submit" disabled={saving || agent.archived}>{saving ? '保存中…' : '保存保活设置'}</Button></DialogFooter>
  </form>
}
