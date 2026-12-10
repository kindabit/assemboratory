import { useId, useState, type FormEvent } from 'react'
import { Loader2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'
import { createAgent } from '@/lib/api'
import type { Agent, AgentPreset } from '@/types/contract'
import { DirectoryPicker } from './DirectoryPicker'
import { formatCreateAgentError, validateCreateAgent } from './create-agent'
import './create-agent.css'

export interface CreateAgentDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** 由调用方提供，创建时只提交预设名称。 */
  presets: readonly AgentPreset[]
  onCreated?: (agent: Agent) => void
}

/**
 * 新建 Agent：名称、预设与必选工作目录。
 *
 * 创建失败保留表单与错误信息；成功先通知 `onCreated` 再关闭。
 * 工作目录只能通过目录选择器确定，不接受手动输入或新建目录。
 */
export function CreateAgentDialog({ open, onOpenChange, presets, onCreated }: CreateAgentDialogProps) {
  // 每次从关闭切到打开都换一个 key，让表单以全新草稿重新挂载。
  const [session, setSession] = useState(0)
  const [wasOpen, setWasOpen] = useState(open)
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) setSession((value) => value + 1)
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="create-agent-dialog">
        {open && (
          <CreateAgentForm
            key={session}
            presets={presets}
            onCreated={onCreated}
            onClose={() => onOpenChange(false)}
          />
        )}
      </DialogContent>
    </Dialog>
  )
}

interface CreateAgentFormProps {
  presets: readonly AgentPreset[]
  onCreated?: (agent: Agent) => void
  onClose: () => void
}

function CreateAgentForm({ presets, onCreated, onClose }: CreateAgentFormProps) {
  const nameId = useId()
  const presetId = useId()
  const [name, setName] = useState('')
  const [preset, setPreset] = useState(() => presets[0]?.name ?? '')
  const [cwd, setCwd] = useState<string | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // 预设列表刷新后，已选项可能已不存在；渲染期回退到第一个可用预设。
  const selectedPreset = presets.some((item) => item.name === preset)
    ? preset
    : (presets[0]?.name ?? '')
  const validationError = validateCreateAgent({ name, preset: selectedPreset, cwd })
  const canSubmit = !submitting && validationError === null

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (submitting) return
    if (validationError !== null) {
      setError(validationError)
      return
    }
    setSubmitting(true)
    setError(null)
    try {
      const agent = await createAgent({ name: name.trim(), preset: selectedPreset, cwd: cwd ?? '' })
      onCreated?.(agent)
      onClose()
    } catch (cause) {
      setError(formatCreateAgentError(cause))
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>新建 Agent</DialogTitle>
        <DialogDescription>从预设继承模型配置，创建后会作为新分屏打开。</DialogDescription>
      </DialogHeader>
      <form className="create-agent-form" onSubmit={handleSubmit} noValidate>
        <DialogBody className="create-agent-form__body">
          <div className="create-agent-field">
            <Label htmlFor={nameId}>名称</Label>
            <Input
              id={nameId}
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="例如：代码审查"
              autoComplete="off"
              autoFocus
              disabled={submitting}
            />
          </div>

          <div className="create-agent-field">
            <Label htmlFor={presetId}>Agent 预设</Label>
            <NativeSelect
              id={presetId}
              value={selectedPreset}
              onChange={(event) => setPreset(event.target.value)}
              disabled={submitting || presets.length === 0}
            >
              {presets.length === 0 ? <option value="">没有可用的预设</option> : null}
              {presets.map((item) => (
                <option key={item.name} value={item.name}>
                  {item.name}
                </option>
              ))}
            </NativeSelect>
            {presets.length === 0 && <p className="create-agent-hint">请先创建一个 Agent 预设。</p>}
          </div>

          <div className="create-agent-field create-agent-field--cwd">
            <span className="create-agent-label">
              工作目录
              <span className="create-agent-hint">必选，创建后不可修改</span>
            </span>
            <DirectoryPicker selectedPath={cwd} onSelect={setCwd} disabled={submitting} />
          </div>

          {error !== null && (
            <p className="create-agent-error" role="alert">
              {error}
            </p>
          )}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" type="button" onClick={onClose} disabled={submitting}>
            取消
          </Button>
          <Button type="submit" disabled={!canSubmit}>
            {submitting && <Loader2 className="create-agent-spinner" aria-hidden="true" />}
            {submitting ? '创建中…' : '创建并打开'}
          </Button>
        </DialogFooter>
      </form>
    </>
  )
}
