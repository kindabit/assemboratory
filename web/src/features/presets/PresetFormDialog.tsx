import { useEffect, useId, useState, type FormEvent } from 'react'
import { AlertCircle, Loader2, RefreshCw } from 'lucide-react'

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
import { Textarea } from '@/components/ui/textarea'
import { listProviders, upsertPreset } from '@/lib/api'
import type { AgentPreset, Provider } from '@/types/contract'

import { ProviderConfigurationFields } from './ProviderConfigurationFields'
import {
  emptyProviderConfigurationDraft,
  parseProviderConfiguration,
  providerConfigurationToDraft,
  type ProviderConfigurationDraft,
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

export function PresetFormDialog({
  open,
  onOpenChange,
  preset = null,
  providers,
  onSaved,
}: PresetFormDialogProps) {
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

function PresetFormBody({
  preset,
  providers: providersProp,
  onCancel,
  onSaved,
}: PresetFormBodyProps) {
  const isEdit = preset !== null
  const generatedId = useId()
  const id = (name: string) => `${generatedId}-${name}`

  const [name, setName] = useState(preset?.name ?? '')
  const [description, setDescription] = useState(preset?.description ?? '')
  const [draft, setDraft] = useState<ProviderConfigurationDraft>(() =>
    preset === null
      ? emptyProviderConfigurationDraft()
      : providerConfigurationToDraft(preset),
  )
  const [apiKey, setApiKey] = useState('')
  const [providers, setProviders] = useState<readonly Provider[]>(
    providersProp ?? [],
  )
  const [providersLoading, setProvidersLoading] = useState(
    providersProp === undefined,
  )
  const [providersError, setProvidersError] = useState<string | null>(null)
  const [reloadToken, setReloadToken] = useState(0)
  const [fieldErrors, setFieldErrors] =
    useState<ProviderConfigurationErrors>({})
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (providersProp !== undefined) {
      setProviders(providersProp)
      setProvidersLoading(false)
      setProvidersError(null)
      return
    }

    let active = true
    setProvidersLoading(true)
    setProvidersError(null)
    listProviders()
      .then((items) => {
        if (active) {
          setProviders(items)
        }
      })
      .catch((reason: unknown) => {
        if (active) {
          setProvidersError(
            reason instanceof Error ? reason.message : '加载 Provider 失败',
          )
        }
      })
      .finally(() => {
        if (active) {
          setProvidersLoading(false)
        }
      })
    return () => {
      active = false
    }
  }, [providersProp, reloadToken])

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
    setFieldErrors(parsed.ok ? {} : parsed.errors)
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
        cacheHeartbeatMinimalContext:
          parsed.value.cacheHeartbeatMinimalContext,
      })
      onSaved(saved)
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : '保存预设失败')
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
          <div className="grid gap-1.5">
            <Label htmlFor={id('name')}>预设名称</Label>
            <Input
              id={id('name')}
              value={name}
              disabled={isEdit || saving}
              autoFocus={!isEdit}
              maxLength={120}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor={id('description')}>描述</Label>
            <Textarea
              id={id('description')}
              value={description}
              disabled={saving}
              placeholder="可选"
              className="min-h-9 resize-y"
              rows={1}
              onChange={(event) => setDescription(event.target.value)}
            />
          </div>
        </div>

        {providersLoading ? (
          <div
            className="flex items-center gap-2 rounded-lg border bg-muted/40 px-4 py-3 text-sm text-muted-foreground"
            role="status"
          >
            <Loader2 className="size-4 animate-spin" />
            正在加载 Provider 与模型元数据…
          </div>
        ) : providersError !== null ? (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/5 px-4 py-3 text-sm text-destructive">
            <span className="flex items-center gap-2">
              <AlertCircle className="size-4" />
              {providersError}
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setReloadToken((token) => token + 1)}
            >
              <RefreshCw className="size-3.5" />
              重试
            </Button>
          </div>
        ) : (
          <ProviderConfigurationFields
            providers={providers}
            value={draft}
            onChange={setDraft}
            errors={fieldErrors}
            disabled={saving}
            idPrefix={id('provider-config')}
          />
        )}

        <div className="grid gap-1.5">
          <Label htmlFor={id('api-key')}>
            {isEdit ? '更新 API Key（留空则保留）' : 'API Key'}
          </Label>
          <Input
            id={id('api-key')}
            type="password"
            value={apiKey}
            disabled={saving}
            autoComplete="new-password"
            spellCheck={false}
            onChange={(event) => setApiKey(event.target.value)}
          />
        </div>

        {error !== null ? (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-lg border border-destructive/40 bg-destructive/5 px-4 py-3 text-sm text-destructive"
          >
            <AlertCircle className="mt-0.5 size-4 shrink-0" />
            <span>{error}</span>
          </div>
        ) : null}
      </DialogBody>

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onCancel} disabled={saving}>
          取消
        </Button>
        <Button
          type="submit"
          disabled={saving || providersLoading || providersError !== null}
        >
          {saving ? (
            <>
              <Loader2 className="size-4 animate-spin" />
              保存中…
            </>
          ) : isEdit ? (
            '保存修改'
          ) : (
            '创建预设'
          )}
        </Button>
      </DialogFooter>
    </form>
  )
}
