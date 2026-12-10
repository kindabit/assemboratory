import { lazy, Suspense, useCallback } from 'react'

import { useToast } from '@/app/toast/toastContext'
import { Spinner } from '@/components/ui'
import { AgentConfigDialog, CacheHeartbeatDialog, CreateAgentDialog } from '@/features/agents'
import { PresetListDialog } from '@/features/presets'
import { SettingsDialog, type EditorSettings } from '@/features/settings'
import { UsageDialog } from '@/features/usage'
import { listPresets } from '@/lib/api'
import { errorMessage } from '@/lib/errors'

import { useWorkspace } from './workspaceContext'
import type { WorkspaceDialog } from './dialogs'

// 文件编辑器带 Monaco，只在真正打开时加载。
const LazyFileBrowserDialog = lazy(() => import('@/features/files/FileBrowserDialog').then((module) => ({ default: module.FileBrowserDialog })))

interface WorkspaceDialogsProps {
  dialog: WorkspaceDialog
  onClose(): void
  settings: EditorSettings
  onSettingsChange(settings: EditorSettings): void
}

/** 根据当前打开的对话框渲染对应内容；关闭时统一回到无对话框状态。 */
export function WorkspaceDialogs({ dialog, onClose, settings, onSettingsChange }: WorkspaceDialogsProps) {
  const { workspace, agents, providers, presets } = useWorkspace()
  const { notify } = useToast()

  const refreshPresets = useCallback(async () => {
    try {
      workspace.setPresets(await listPresets())
    } catch (error) {
      notify(`预设加载失败：${errorMessage(error)}`, true)
    }
  }, [notify, workspace])

  const agent = dialog && 'agentId' in dialog ? (agents.find((item) => item.id === dialog.agentId) ?? null) : null
  const handleOpenChange = (open: boolean) => {
    if (!open) {
      onClose()
    }
  }

  return (
    <>
      <CreateAgentDialog
        open={dialog?.kind === 'create'}
        onOpenChange={handleOpenChange}
        presets={presets}
        onCreated={(created) => {
          workspace.upsertAgent(created)
          workspace.openAgent(created.id)
        }}
      />
      <PresetListDialog
        open={dialog?.kind === 'presets'}
        onOpenChange={handleOpenChange}
        onChanged={() => {
          void refreshPresets()
        }}
      />
      <SettingsDialog open={dialog?.kind === 'settings'} onOpenChange={handleOpenChange} settings={settings} onChange={onSettingsChange} />
      <UsageDialog open={dialog?.kind === 'usage'} onOpenChange={handleOpenChange} providers={providers} />

      {agent && dialog?.kind === 'files' ? (
        <Suspense
          fallback={
            <div className="dialog-loading">
              <Spinner />
              正在加载文件编辑器…
            </div>
          }
        >
          <LazyFileBrowserDialog agent={agent} open onOpenChange={handleOpenChange} />
        </Suspense>
      ) : null}
      {agent && dialog?.kind === 'config' ? (
        <AgentConfigDialog agent={agent} providers={providers} open onOpenChange={handleOpenChange} onSaved={(saved) => workspace.upsertAgent(saved)} />
      ) : null}
      {agent && dialog?.kind === 'heartbeat' ? (
        <CacheHeartbeatDialog agent={agent} open onOpenChange={handleOpenChange} onSaved={(saved) => workspace.upsertAgent(saved)} />
      ) : null}
    </>
  )
}
