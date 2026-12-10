import { useState, type FormEvent } from 'react'
import { RefreshCw } from 'lucide-react'

import { Button, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, Field, Input, Notice, Spinner, Textarea } from '@/components/ui'
import { listProviders, upsertPreset } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { useAsyncResource } from '@/lib/useAsyncResource'
import type { AgentPreset, Provider } from '@/types/contract'

import { ProviderConfigurationFields } from './ProviderConfigurationFields'
import {
  completeProviderConfigurationDraft,
  emptyProviderConfigurationDraft,
  parseProviderConfiguration,
  providerConfigurationToDraft,
  type ProviderConfigurationErrors,
} from './providerConfiguration'

export interface PresetFormDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** `null` / 省略表示新建；传入对象表示编辑。 */
  preset?: AgentPreset | null
  /**
   * 已加载的 Provider 元数据。列表对话框会直接传入以避免重复请求；
   * 省略时组件在打开后自行调用 `listProviders()`。
   */
  providers?: readonly Provider[]
  onSaved?: (preset: AgentPreset) => void
}

export function PresetFormDialog({ open, onOpenChange, preset = null, providers, onSaved }: PresetFormDialogProps) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[calc(100dvh-1rem)] max-w-3xl">
        {open ? (
          <PresetFormBody
            key={preset?.name ?? '__new__'}
            preset={preset}
            providers={providers}
            onCancel={() => onOpenChange(false)}
            onSaved={(saved) => {
              onSaved?.(saved)
              onOpenChange(false)
            }}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

interface PresetFormBodyProps {
  preset: AgentPreset | null
  providers: readonly Provider[] | undefined
  onCancel: () => void
  onSaved: (preset: AgentPreset) => void
}

function PresetFormBody({ preset, providers: providersProp, onCancel, onSaved }: PresetFormBodyProps) {
  const isEdit = preset !== null
  const [name, setName] = useState(preset?.name ?? '')
  const [description, setDescription] = useState(preset?.description ?? '')
  const [storedDraft, setStoredDraft] = useState(() => (preset === null ? emptyProviderConfigurationDraft() : providerConfigurationToDraft(preset)))
  const [apiKey, setApiKey] = useState('')
  const [fieldErrors, setFieldErrors] = useState<ProviderConfigurationErrors>({})
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const {
    data: loadedProviders,
    error: providersError,
    loading: providersLoading,
    reload: reloadProviders,
  } = useAsyncResource(listProviders, 'providers', { enabled: providersProp === undefined })
  const providers = providersProp ?? loadedProviders ?? []
  // Provider 元数据到达后补齐空白的 Provider / 模型选择。
  const draft = completeProviderConfigurationDraft(storedDraft, providers)

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    setError(null)

    const trimmedName = name.trim()
    if (trimmedName === '') {
      setError('预设名称不能为空')
      return
    }
    if (!isEdit && apiKey.trim() === '') {
      setError('新建预设必须填写 API Key')
      return
    }

    const parsed = parseProviderConfiguration(draft, providers)
    setFieldErrors(parsed.errors)
    if (!parsed.ok) {
      setError('请检查 Provider、模型和网络参数')
      return
    }

    setSaving(true)
    try {
      const saved = await upsertPreset({
        name: trimmedName,
        description,
        providerId: parsed.value.providerId,
        modelId: parsed.value.modelId,
        format: parsed.value.format,
        preset: parsed.value.preset,
        key: apiKey === '' ? null : apiKey,
        networkParameter: parsed.value.networkParameter,
        networkErrorRetry: parsed.value.networkErrorRetry,
        serverErrorRetry: parsed.value.serverErrorRetry,
        malformedOutputRetry: parsed.value.malformedOutputRetry,
        cacheHeartbeatInterval: parsed.value.cacheHeartbeatInterval,
        cacheHeartbeatMinimalContext: parsed.value.cacheHeartbeatMinimalContext,
      })
      onSaved(saved)
    } catch (reason) {
      setError(errorMessage(reason, '保存预设失败'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="flex min-h-0 flex-col" onSubmit={handleSubmit}>
      <DialogHeader>
        <DialogTitle>{isEdit ? '编辑预设' : '新建预设'}</DialogTitle>
        <DialogDescription>
          API Key 由服务端保存到操作系统 keyring，不会写入浏览器存储。
          {isEdit ? ' 留空表示保留现有 API Key。' : ''}
        </DialogDescription>
      </DialogHeader>

      <DialogBody className="grid gap-5">
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="预设名称">
            {({ id }) => <Input id={id} value={name} disabled={isEdit || saving} autoFocus={!isEdit} maxLength={120} onChange={(event) => setName(event.target.value)} />}
          </Field>
          <Field label="描述">
            {({ id }) => (
              <Textarea id={id} value={description} disabled={saving} placeholder="可选" className="min-h-9 resize-y" rows={1} onChange={(event) => setDescription(event.target.value)} />
            )}
          </Field>
        </div>

        {providersProp === undefined && providersLoading ? (
          <div role="status" className="flex items-center gap-2 rounded-lg border bg-muted/40 px-4 py-3 text-sm text-muted-foreground">
            <Spinner />
            正在加载 Provider 与模型元数据…
          </div>
        ) : providersProp === undefined && providersError !== null ? (
          <Notice
            action={
              <Button type="button" variant="outline" size="sm" onClick={reloadProviders}>
                <RefreshCw />
                重试
              </Button>
            }
          >
            {providersError}
          </Notice>
        ) : (
          <ProviderConfigurationFields providers={providers} value={draft} onChange={setStoredDraft} errors={fieldErrors} disabled={saving} />
        )}

        <Field label={isEdit ? '更新 API Key（留空则保留）' : 'API Key'}>
          {({ id }) => (
            <Input id={id} type="password" value={apiKey} disabled={saving} autoComplete="new-password" spellCheck={false} onChange={(event) => setApiKey(event.target.value)} />
          )}
        </Field>

        {error !== null ? <Notice>{error}</Notice> : null}
      </DialogBody>

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onCancel} disabled={saving}>
          取消
        </Button>
        <Button type="submit" disabled={saving || (providersProp === undefined && (providersLoading || providersError !== null))}>
          {saving ? <Spinner /> : null}
          {saving ? '保存中…' : isEdit ? '保存修改' : '创建预设'}
        </Button>
      </DialogFooter>
    </form>
  )
}
