import { useState, type FormEvent } from 'react'

import { Button, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Field, Input, NativeSelect, Notice, Spinner } from '@/components/ui'
import { createAgent } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import type { Agent, AgentPreset } from '@/types/contract'
import { DirectoryPicker } from './DirectoryPicker'
import { validateCreateAgent } from './create-agent'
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
 * 关闭时卸载表单，再次打开总是从空白草稿开始。
 */
export function CreateAgentDialog({ open, onOpenChange, presets, onCreated }: CreateAgentDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-2xl">
        {open && <CreateAgentForm presets={presets} onCreated={onCreated} onClose={() => onOpenChange(false)} />}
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
  const [name, setName] = useState('')
  const [preset, setPreset] = useState(() => presets[0]?.name ?? '')
  const [cwd, setCwd] = useState<string | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // 预设列表刷新后，已选项可能已不存在；渲染期回退到第一个可用预设。
  const selectedPreset = presets.some((item) => item.name === preset) ? preset : (presets[0]?.name ?? '')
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
      setError(errorMessage(cause, '创建 Agent 失败，请重试。'))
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
          <Field label="名称">
            {({ id }) => (
              <Input
                id={id}
                value={name}
                onChange={(event) => setName(event.target.value)}
                placeholder="例如：代码审查"
                autoComplete="off"
                autoFocus
                disabled={submitting}
              />
            )}
          </Field>

          <Field label="Agent 预设" hint={presets.length === 0 ? '请先创建一个 Agent 预设。' : undefined}>
            {({ id }) => (
              <NativeSelect id={id} value={selectedPreset} onChange={(event) => setPreset(event.target.value)} disabled={submitting || presets.length === 0}>
                {presets.length === 0 ? <option value="">没有可用的预设</option> : null}
                {presets.map((item) => (
                  <option key={item.name} value={item.name}>
                    {item.name}
                  </option>
                ))}
              </NativeSelect>
            )}
          </Field>

          <div className="create-agent-field">
            <span className="create-agent-label">
              工作目录
              <span className="create-agent-hint">必选，创建后不可修改</span>
            </span>
            <DirectoryPicker selectedPath={cwd} onSelect={setCwd} disabled={submitting} />
          </div>

          {error !== null && <Notice>{error}</Notice>}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" type="button" onClick={onClose} disabled={submitting}>
            取消
          </Button>
          <Button type="submit" disabled={!canSubmit}>
            {submitting && <Spinner />}
            {submitting ? '创建中…' : '创建并打开'}
          </Button>
        </DialogFooter>
      </form>
    </>
  )
}
