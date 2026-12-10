import { useEffect, useState } from 'react'
import {
  AlertCircle,
  HeartPulse,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from '@/components/ui/card'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { deletePreset, listPresets, listProviders } from '@/lib/api'
import type { AgentPreset, Provider } from '@/types/contract'

import { PresetFormDialog } from './PresetFormDialog'
import { formatLabel, presetLabel } from './providerConfiguration'

export interface PresetListDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** 列表或预设被创建、编辑、删除后触发，便于父组件刷新 Agent 创建表单。 */
  onChanged?: () => void
}

export function PresetListDialog({
  open,
  onOpenChange,
  onChanged,
}: PresetListDialogProps) {
  const [presets, setPresets] = useState<AgentPreset[]>([])
  const [providers, setProviders] = useState<Provider[]>([])
  const [providersLoaded, setProvidersLoaded] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [reloadToken, setReloadToken] = useState(0)

  const [formOpen, setFormOpen] = useState(false)
  const [editingPreset, setEditingPreset] = useState<AgentPreset | null>(null)

  const [confirmDelete, setConfirmDelete] = useState<string | null>(null)
  const [deletingName, setDeletingName] = useState<string | null>(null)
  const [deleteError, setDeleteError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) {
      return
    }
    let active = true
    setLoading(true)
    setError(null)
    Promise.all([listPresets(), listProviders()])
      .then(([nextPresets, nextProviders]: [AgentPreset[], Provider[]]) => {
        if (!active) {
          return
        }
        nextPresets.sort((left, right) => left.name.localeCompare(right.name))
        setPresets(nextPresets)
        setProviders(nextProviders)
        setProvidersLoaded(true)
      })
      .catch((reason: unknown) => {
        if (active) {
          setError(reason instanceof Error ? reason.message : '加载预设失败')
        }
      })
      .finally(() => {
        if (active) {
          setLoading(false)
        }
      })
    return () => {
      active = false
    }
  }, [open, reloadToken])

  useEffect(() => {
    if (!open) {
      setFormOpen(false)
      setEditingPreset(null)
      setConfirmDelete(null)
      setDeleteError(null)
    }
  }, [open])

  const openCreate = () => {
    setEditingPreset(null)
    setFormOpen(true)
  }

  const openEdit = (preset: AgentPreset) => {
    setEditingPreset(preset)
    setFormOpen(true)
  }

  const handleSaved = (saved: AgentPreset) => {
    setPresets((previous) => {
      const next = previous.filter((item) => item.name !== saved.name)
      next.push(saved)
      next.sort((left, right) => left.name.localeCompare(right.name))
      return next
    })
    onChanged?.()
  }

  const handleDelete = async (name: string) => {
    setDeletingName(name)
    setDeleteError(null)
    try {
      await deletePreset(name)
      setPresets((previous) => previous.filter((item) => item.name !== name))
      setConfirmDelete(null)
      onChanged?.()
    } catch (reason) {
      setDeleteError(
        reason instanceof Error ? reason.message : `删除预设“${name}”失败`,
      )
    } finally {
      setDeletingName(null)
    }
  }

  const providerName = (providerId: string) =>
    providers.find((provider) => provider.id === providerId)?.name ?? providerId

  return (
    <>
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent className="max-h-[calc(100dvh-1rem)] max-w-3xl">
          <DialogHeader>
            <DialogTitle>Agent 预设</DialogTitle>
            <DialogDescription>
              预设保存 Provider、模型、网络参数和缓存保活策略，创建 Agent 时直接复用。
            </DialogDescription>
          </DialogHeader>

          <DialogBody className="grid gap-4">
            {loading ? (
              <div role="status" className="flex items-center gap-2 py-8 text-sm text-muted-foreground">
                <Loader2 className="size-4 animate-spin" />
                正在加载预设…
              </div>
            ) : error !== null ? (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/40 bg-destructive/5 px-4 py-3 text-sm text-destructive">
                <span className="flex items-center gap-2">
                  <AlertCircle className="size-4" />
                  {error}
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
            ) : presets.length === 0 ? (
              <div className="flex flex-col items-center gap-2 rounded-lg border border-dashed px-6 py-12 text-center">
                <p className="text-sm font-medium">还没有预设</p>
                <p className="text-xs text-muted-foreground">
                  新建一个预设后即可用它创建 Agent。
                </p>
                <Button type="button" size="sm" className="mt-2" onClick={openCreate}>
                  <Plus className="size-4" />
                  新建预设
                </Button>
              </div>
            ) : (
              <div className="grid gap-3 sm:grid-cols-2">
                {presets.map((preset) => {
                  const isConfirming = confirmDelete === preset.name
                  const isDeleting = deletingName === preset.name
                  return (
                    <Card key={preset.name} className="flex flex-col">
                      <CardHeader className="pb-3">
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0">
                            <CardTitle className="truncate text-base">
                              {preset.name}
                            </CardTitle>
                            <CardDescription className="mt-1 line-clamp-2">
                              {preset.description.trim() === ''
                                ? '无描述'
                                : preset.description}
                            </CardDescription>
                          </div>
                          <Badge variant="secondary" className="shrink-0">
                            {presetLabel(preset.preset)}
                          </Badge>
                        </div>
                      </CardHeader>
                      <CardContent className="grid flex-1 content-start gap-2 text-xs text-muted-foreground">
                        <p className="truncate" title={preset.modelId}>
                          {providerName(preset.providerId)} · {preset.modelId}
                        </p>
                        <p>{formatLabel(preset.format)}</p>
                        <p className="flex items-center gap-1.5">
                          <HeartPulse className="size-3.5" />
                          {preset.cacheHeartbeatInterval === 0
                            ? '缓存保活关闭'
                            : `每 ${preset.cacheHeartbeatInterval} 分钟保活（最少 ${preset.cacheHeartbeatMinimalContext} tokens）`}
                        </p>
                      </CardContent>
                      <div className="flex flex-wrap items-center justify-between gap-2 border-t px-5 py-3">
                        {isConfirming ? (
                          <div className="flex w-full items-center justify-between gap-2">
                            <span className="text-xs text-destructive">
                              删除预设“{preset.name}”？
                            </span>
                            <div className="flex gap-1.5">
                              <Button
                                type="button"
                                size="sm"
                                variant="ghost"
                                disabled={isDeleting}
                                onClick={() => setConfirmDelete(null)}
                              >
                                取消
                              </Button>
                              <Button
                                type="button"
                                size="sm"
                                variant="destructive"
                                disabled={isDeleting}
                                onClick={() => void handleDelete(preset.name)}
                              >
                                {isDeleting ? (
                                  <Loader2 className="size-3.5 animate-spin" />
                                ) : (
                                  <Trash2 className="size-3.5" />
                                )}
                                确认删除
                              </Button>
                            </div>
                          </div>
                        ) : (
                          <>
                            <Button
                              type="button"
                              size="sm"
                              variant="ghost"
                              onClick={() => openEdit(preset)}
                            >
                              <Pencil className="size-3.5" />
                              编辑
                            </Button>
                            <Button
                              type="button"
                              size="sm"
                              variant="ghost"
                              className="text-destructive hover:text-destructive"
                              onClick={() => {
                                setDeleteError(null)
                                setConfirmDelete(preset.name)
                              }}
                            >
                              <Trash2 className="size-3.5" />
                              删除
                            </Button>
                          </>
                        )}
                      </div>
                    </Card>
                  )
                })}
              </div>
            )}

            {deleteError !== null ? (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-lg border border-destructive/40 bg-destructive/5 px-4 py-3 text-sm text-destructive"
              >
                <AlertCircle className="mt-0.5 size-4 shrink-0" />
                <span>{deleteError}</span>
              </div>
            ) : null}
          </DialogBody>

          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              关闭
            </Button>
            {presets.length > 0 && !loading && error === null ? (
              <Button type="button" onClick={openCreate}>
                <Plus className="size-4" />
                新建预设
              </Button>
            ) : null}
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <PresetFormDialog
        open={formOpen}
        onOpenChange={setFormOpen}
        preset={editingPreset}
        providers={providersLoaded ? providers : undefined}
        onSaved={handleSaved}
      />
    </>
  )
}
