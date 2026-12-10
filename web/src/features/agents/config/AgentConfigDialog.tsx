import { useState, type FormEvent } from 'react'

import { Button, Checkbox, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Field, Input, Notice } from '@/components/ui'
import { parseProviderConfiguration, ProviderConfigurationFields, providerConfigurationToDraft, type ProviderConfigurationErrors } from '@/features/presets'
import { configAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { Agent, Provider } from '@/types/contract'
import './agent-config.css'

export interface AgentConfigDialogProps {
  agent: Agent
  providers: readonly Provider[]
  open: boolean
  onOpenChange(open: boolean): void
  onSaved(agent: Agent): void
}

/** 调整单个 Agent 的模型、网络参数、API Key 与自动审批；工作目录创建后不可修改。 */
export function AgentConfigDialog({ agent, providers, open, onOpenChange, onSaved }: AgentConfigDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-3xl">
        <DialogHeader>
          <DialogTitle>配置 Agent</DialogTitle>
          <DialogDescription>{agent.name} · 工作目录创建后不可修改</DialogDescription>
        </DialogHeader>
        {open && <AgentConfigForm agent={agent} providers={providers} onSaved={onSaved} onClose={() => onOpenChange(false)} />}
      </DialogContent>
    </Dialog>
  )
}

interface AgentConfigFormProps {
  agent: Agent
  providers: readonly Provider[]
  onSaved(agent: Agent): void
  onClose(): void
}

function AgentConfigForm({ agent, providers, onSaved, onClose }: AgentConfigFormProps) {
  const [draft, setDraft] = useState(() => providerConfigurationToDraft(agent))
  const [errors, setErrors] = useState<ProviderConfigurationErrors>({})
  const [key, setKey] = useState('')
  const [autoMode, setAutoMode] = useState(agent.autoMode)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const locked = agent.actorRunning || agent.archived
  const disabled = saving || locked

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const parsed = parseProviderConfiguration(draft, providers)
    if (!parsed.ok) {
      setErrors(parsed.errors)
      return
    }
    setSaving(true)
    setError(null)
    setErrors({})
    try {
      const saved = await configAgent(agent.id, { ...parsed.value, key: key.trim() || null, autoMode })
      onSaved(saved)
      onClose()
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="agent-config-form" onSubmit={(event) => void save(event)}>
      <DialogBody className="agent-config-body">
        <div className="agent-config-cwd">
          <span>当前工作目录</span>
          <code>{agent.cwd}</code>
        </div>
        {locked && <Notice tone="info">运行中或已归档的 Agent 不能修改配置。</Notice>}
        <ProviderConfigurationFields providers={providers} value={draft} onChange={setDraft} errors={errors} disabled={disabled} />
        <Field label="更新 API Key（留空则保留）">
          {({ id }) => <Input id={id} type="password" autoComplete="off" value={key} disabled={disabled} onChange={(event) => setKey(event.target.value)} />}
        </Field>
        <label className="agent-config-auto">
          <Checkbox checked={autoMode} disabled={disabled} onCheckedChange={(value) => setAutoMode(value === true)} />
          <span>
            <strong>自动批准全部工具审批</strong>
            <small>仅影响审批，不会跳过需要用户回答的问题。</small>
          </span>
        </label>
        {error !== null && <Notice>{error}</Notice>}
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" type="button" disabled={saving} onClick={onClose}>
          取消
        </Button>
        <Button type="submit" disabled={disabled}>
          {saving ? '保存中…' : '保存配置'}
        </Button>
      </DialogFooter>
    </form>
  )
}
