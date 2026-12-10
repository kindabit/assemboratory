import { useState, type FormEvent } from 'react'

import { Button, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Field, Input, Notice } from '@/components/ui'
import { cacheHeartbeatDeadlineForSave, remainingCacheHeartbeatHours } from '@/features/presets'
import { toggleCacheHeartbeat } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { Agent } from '@/types/contract'
import './agent-config.css'

export interface CacheHeartbeatDialogProps {
  agent: Agent
  open: boolean
  onOpenChange(open: boolean): void
  onSaved(agent: Agent): void
}

/** 设置缓存保活的截止时间；没有修改输入框时保留原来的截止时间。 */
export function CacheHeartbeatDialog({ agent, open, onOpenChange, onSaved }: CacheHeartbeatDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>缓存保活</DialogTitle>
          <DialogDescription>{agent.name} · 设置保活截止时间，未修改时保留原截止时间</DialogDescription>
        </DialogHeader>
        {open && <CacheHeartbeatForm agent={agent} onSaved={onSaved} onClose={() => onOpenChange(false)} />}
      </DialogContent>
    </Dialog>
  )
}

interface CacheHeartbeatFormProps {
  agent: Agent
  onSaved(agent: Agent): void
  onClose(): void
}

function CacheHeartbeatForm({ agent, onSaved, onClose }: CacheHeartbeatFormProps) {
  const [initial] = useState(() => ({
    value: remainingCacheHeartbeatHours(agent.maxCacheHeartbeatTime, Date.now()) ?? '',
    deadline: agent.maxCacheHeartbeatTime,
  }))
  const [hours, setHours] = useState(initial.value)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    setSaving(true)
    setError(null)
    try {
      const deadline = cacheHeartbeatDeadlineForSave(hours, initial.value, initial.deadline, Date.now())
      onSaved(await toggleCacheHeartbeat(agent.id, deadline))
      onClose()
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form onSubmit={(event) => void save(event)}>
      <DialogBody className="grid gap-4">
        <Field label="保活时长（小时，留空或 0 关闭）">
          {({ id }) => (
            <Input id={id} type="number" min="0" step="any" value={hours} disabled={saving || agent.archived} onChange={(event) => setHours(event.target.value)} />
          )}
        </Field>
        <p className="agent-config-note">
          心跳间隔为 {agent.cacheHeartbeatInterval} 分钟，最小上下文为 {agent.cacheHeartbeatMinimalContext} tokens；可在 Agent 配置中修改。
        </p>
        {error !== null && <Notice>{error}</Notice>}
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" type="button" disabled={saving} onClick={onClose}>
          取消
        </Button>
        <Button type="submit" disabled={saving || agent.archived}>
          {saving ? '保存中…' : '保存保活设置'}
        </Button>
      </DialogFooter>
    </form>
  )
}
