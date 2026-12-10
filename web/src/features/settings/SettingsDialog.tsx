import { useId, useState, type FormEvent } from 'react'

import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { RadioGroup, RadioGroupItem } from '@/components/ui/radio-group'
import { Separator } from '@/components/ui/separator'
import { cn } from '@/lib/utils'

import {
  MAX_SPACE_COUNT,
  MIN_SPACE_COUNT,
  clampSpaceCount,
  normalizeEditorSettings,
  sendModeHint,
  tabModeHint,
  type EditorSettings,
  type SendMode,
  type TabMode,
} from './editorSettings'

export interface SettingsDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** 当前已持久化的设置，由父组件持有。 */
  settings: EditorSettings
  /** 点击“保存”时提交归一化后的完整设置。 */
  onChange: (settings: EditorSettings) => void
}

const SEND_MODE_OPTIONS: ReadonlyArray<{
  value: SendMode
  label: string
  description: string
}> = [
  {
    value: 'ctrl-enter',
    label: 'Ctrl / ⌘ + Enter 发送',
    description: 'Enter 换行，适合需要频繁输入多行内容的场景。',
  },
  {
    value: 'enter',
    label: 'Enter 发送',
    description: 'Shift + Enter 换行，适合即时对话。',
  },
]

const TAB_MODE_OPTIONS: ReadonlyArray<{
  value: TabMode
  label: string
  description: string
}> = [
  {
    value: 'spaces',
    label: '空格',
    description: 'Tab 插入固定数量的空格，便于跨编辑器对齐。',
  },
  {
    value: 'tab',
    label: '制表符',
    description: 'Tab 插入真正的制表符（\\t）。',
  },
]

export function SettingsDialog({
  open,
  onOpenChange,
  settings,
  onChange,
}: SettingsDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl">
        {open ? (
          <SettingsForm
            settings={settings}
            onCancel={() => onOpenChange(false)}
            onSave={(next) => {
              onChange(next)
              onOpenChange(false)
            }}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

interface SettingsFormProps {
  settings: EditorSettings
  onCancel: () => void
  onSave: (settings: EditorSettings) => void
}

function SettingsForm({ settings, onCancel, onSave }: SettingsFormProps) {
  const [draft, setDraft] = useState<EditorSettings>(() =>
    normalizeEditorSettings(settings),
  )
  const sendLabelId = useId()
  const tabLabelId = useId()
  const spaceCountId = useId()

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    onSave(normalizeEditorSettings(draft))
  }

  return (
    <form className="flex min-h-0 flex-col" onSubmit={handleSubmit}>
      <DialogHeader>
        <DialogTitle>编辑器设置</DialogTitle>
        <DialogDescription>
          发送快捷键与 Tab 行为会保存在本机浏览器中，并自动兼容旧版设置。
        </DialogDescription>
      </DialogHeader>

      <DialogBody className="grid gap-6">
        <section className="grid gap-3" aria-labelledby={sendLabelId}>
          <div>
            <h3 id={sendLabelId} className="text-sm font-medium">
              发送方式
            </h3>
            <p className="mt-1 text-xs text-muted-foreground">
              {sendModeHint(draft.sendMode)}
            </p>
          </div>
          <RadioGroup
            value={draft.sendMode}
            onValueChange={(value) =>
              setDraft((previous) => ({
                ...previous,
                sendMode: value as SendMode,
              }))
            }
            className="grid gap-2"
          >
            {SEND_MODE_OPTIONS.map((option) => (
              <Label
                key={option.value}
                htmlFor={`send-${option.value}`}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-lg border p-3 font-normal transition-colors',
                  draft.sendMode === option.value
                    ? 'border-primary bg-accent'
                    : 'border-border hover:bg-muted/60',
                )}
              >
                <RadioGroupItem
                  id={`send-${option.value}`}
                  value={option.value}
                  className="mt-0.5"
                />
                <span className="grid gap-0.5">
                  <span className="text-sm font-medium">{option.label}</span>
                  <span className="text-xs text-muted-foreground">
                    {option.description}
                  </span>
                </span>
              </Label>
            ))}
          </RadioGroup>
          <p className="rounded-md bg-muted/60 px-3 py-2 text-xs text-muted-foreground">
            使用中文等输入法时，候选词确认期间按 Enter 只会确认候选词，不会发送消息。
          </p>
        </section>

        <Separator />

        <section className="grid gap-3" aria-labelledby={tabLabelId}>
          <div>
            <h3 id={tabLabelId} className="text-sm font-medium">
              Tab 键行为
            </h3>
            <p className="mt-1 text-xs text-muted-foreground">
              {tabModeHint(draft.tabMode, draft.spaceCount)}
            </p>
          </div>
          <RadioGroup
            value={draft.tabMode}
            onValueChange={(value) =>
              setDraft((previous) => ({
                ...previous,
                tabMode: value as TabMode,
              }))
            }
            className="grid gap-2"
          >
            {TAB_MODE_OPTIONS.map((option) => (
              <Label
                key={option.value}
                htmlFor={`tab-${option.value}`}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-lg border p-3 font-normal transition-colors',
                  draft.tabMode === option.value
                    ? 'border-primary bg-accent'
                    : 'border-border hover:bg-muted/60',
                )}
              >
                <RadioGroupItem
                  id={`tab-${option.value}`}
                  value={option.value}
                  className="mt-0.5"
                />
                <span className="grid gap-0.5">
                  <span className="text-sm font-medium">{option.label}</span>
                  <span className="text-xs text-muted-foreground">
                    {option.description}
                  </span>
                </span>
              </Label>
            ))}
          </RadioGroup>

          <div className="flex items-center justify-between gap-4 rounded-lg border p-3">
            <div>
              <Label htmlFor={spaceCountId}>空格数量</Label>
              <p className="mt-1 text-xs text-muted-foreground">
                仅在“空格”模式下生效，可设置 {MIN_SPACE_COUNT}–{MAX_SPACE_COUNT} 个。
              </p>
            </div>
            <Input
              id={spaceCountId}
              type="number"
              min={MIN_SPACE_COUNT}
              max={MAX_SPACE_COUNT}
              step={1}
              inputMode="numeric"
              disabled={draft.tabMode !== 'spaces'}
              value={draft.spaceCount}
              onChange={(event) =>
                setDraft((previous) => ({
                  ...previous,
                  spaceCount: clampSpaceCount(
                    Number(event.target.value) || MIN_SPACE_COUNT,
                  ),
                }))
              }
              className="w-20 text-center tabular-nums"
            />
          </div>
        </section>
      </DialogBody>

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onCancel}>
          取消
        </Button>
        <Button type="submit">保存设置</Button>
      </DialogFooter>
    </form>
  )
}
