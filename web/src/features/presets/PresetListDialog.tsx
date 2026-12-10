import { useState } from 'react'
import { HeartPulse, Pencil, Plus, RefreshCw, SlidersHorizontal, Trash2 } from 'lucide-react'

import { Badge, Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Dialog, DialogBody, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, EmptyState, Notice, Spinner } from '@/components/ui'
import { deletePreset, listPresets, listProviders } from '@/lib/api'
import { errorMessage } from '@/lib/errors'
import { useAsyncResource } from '@/lib/useAsyncResource'
import type { AgentPreset } from '@/types/contract'

import { PresetFormDialog } from './PresetFormDialog'
import { formatLabel, presetLabel } from './providerConfiguration'

export interface PresetListDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** 列表或预设被创建、编辑、删除后触发，便于父组件刷新 Agent 创建表单。 */
  onChanged?: () => void
}

interface PresetListData {
  presets: AgentPreset[]
  providers: Awaited<ReturnType<typeof listProviders>>
}

async function loadPresetList(): Promise<PresetListData> {
  const [presets, providers] = await Promise.all([listPresets(), listProviders()])
  presets.sort((left, right) => left.name.localeCompare(right.name))
  return { presets, providers }
}

function byName(left: AgentPreset, right: AgentPreset): number {
  return left.name.localeCompare(right.name)
}

export function PresetListDialog({ open, onOpenChange, onChanged }: PresetListDialogProps) {
  const { data, error, loading, reload, setData } = useAsyncResource(loadPresetList, 'presets', { enabled: open, resetWhenDisabled: false })
  const [formOpen, setFormOpen] = useState(false)
  const [editingPreset, setEditingPreset] = useState<AgentPreset | null>(null)
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null)
  const [deletingName, setDeletingName] = useState<string | null>(null)
  const [deleteError, setDeleteError] = useState<string | null>(null)

  const presets = data?.presets ?? []
  const providerName = (providerId: string) => data?.providers.find((provider) => provider.id === providerId)?.name ?? providerId

  function handleOpenChange(next: boolean) {
    if (!next) {
      setFormOpen(false)
      setEditingPreset(null)
      setConfirmDelete(null)
      setDeleteError(null)
    }
    onOpenChange(next)
  }

  function openCreate() {
    setEditingPreset(null)
    setFormOpen(true)
  }

  function openEdit(preset: AgentPreset) {
    setEditingPreset(preset)
    setFormOpen(true)
  }

  function handleSaved(saved: AgentPreset) {
    setData((previous) => previous && { ...previous, presets: [...previous.presets.filter((item) => item.name !== saved.name), saved].sort(byName) })
    onChanged?.()
  }

  async function handleDelete(name: string) {
    setDeletingName(name)
    setDeleteError(null)
    try {
      await deletePreset(name)
      setData((previous) => previous && { ...previous, presets: previous.presets.filter((item) => item.name !== name) })
      setConfirmDelete(null)
      onChanged?.()
    } catch (reason) {
      setDeleteError(errorMessage(reason, `删除预设“${name}”失败`))
    } finally {
      setDeletingName(null)
    }
  }

  return (
    <>
      <Dialog open={open} onOpenChange={handleOpenChange}>
        <DialogContent className="max-h-[calc(100dvh-1rem)] max-w-3xl">
          <DialogHeader>
            <DialogTitle>Agent 预设</DialogTitle>
            <DialogDescription>预设保存 Provider、模型、网络参数和缓存保活策略，创建 Agent 时直接复用。</DialogDescription>
          </DialogHeader>

          <DialogBody className="grid gap-4">
            {loading ? (
              <div role="status" className="flex items-center gap-2 py-8 text-sm text-muted-foreground">
                <Spinner />
                正在加载预设…
              </div>
            ) : error !== null ? (
              <Notice
                action={
                  <Button type="button" variant="outline" size="sm" onClick={reload}>
                    <RefreshCw />
                    重试
                  </Button>
                }
              >
                {error}
              </Notice>
            ) : presets.length === 0 ? (
              <EmptyState icon={<SlidersHorizontal />} title="还没有预设" description="新建一个预设后即可用它创建 Agent。">
                <Button type="button" size="sm" onClick={openCreate}>
                  <Plus />
                  新建预设
                </Button>
              </EmptyState>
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
                            <CardTitle className="truncate text-base">{preset.name}</CardTitle>
                            <CardDescription className="mt-1 line-clamp-2">{preset.description.trim() === '' ? '无描述' : preset.description}</CardDescription>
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
                            <span className="text-xs text-destructive">删除预设“{preset.name}”？</span>
                            <div className="flex gap-1.5">
                              <Button type="button" size="sm" variant="ghost" disabled={isDeleting} onClick={() => setConfirmDelete(null)}>
                                取消
                              </Button>
                              <Button type="button" size="sm" variant="destructive" disabled={isDeleting} onClick={() => void handleDelete(preset.name)}>
                                {isDeleting ? <Spinner /> : <Trash2 />}
                                确认删除
                              </Button>
                            </div>
                          </div>
                        ) : (
                          <>
                            <Button type="button" size="sm" variant="ghost" onClick={() => openEdit(preset)}>
                              <Pencil />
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
                              <Trash2 />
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

            {deleteError !== null ? <Notice>{deleteError}</Notice> : null}
          </DialogBody>

          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => handleOpenChange(false)}>
              关闭
            </Button>
            {presets.length > 0 && !loading && error === null ? (
              <Button type="button" onClick={openCreate}>
                <Plus />
                新建预设
              </Button>
            ) : null}
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <PresetFormDialog open={formOpen} onOpenChange={setFormOpen} preset={editingPreset} providers={data?.providers} onSaved={handleSaved} />
    </>
  )
}
