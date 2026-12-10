import { useCallback, useEffect, useMemo, useState } from 'react'

import { ToastRegion } from '@/app/toast/ToastRegion'
import { Spinner } from '@/components/ui'
import { AgentPanel } from '@/features/conversation'
import { useEditorSettings } from '@/features/settings'

import { Sidebar } from './Sidebar'
import { Welcome } from './Welcome'
import { WorkspaceDialogs } from './WorkspaceDialogs'
import { useWorkspace } from './workspaceContext'
import type { WorkspaceDialog, WorkspaceDialogActions } from './dialogs'
import './workspace.css'

/** 工作区初始化完成后，利用浏览器空闲时间预热 Monaco。 */
function useMonacoPreload(initialized: boolean) {
  useEffect(() => {
    if (!initialized) return
    let cancelled = false
    void import('@/features/files/monaco/setup')
      .then(({ scheduleMonacoPreload }) => {
        if (!cancelled) scheduleMonacoPreload()
      })
      .catch((error: unknown) => console.warn('Monaco preload failed', error))
    return () => {
      cancelled = true
    }
  }, [initialized])
}

/** 工作台外壳：侧栏、主区域（引导页或分屏）、对话框与通知。 */
export function Workspace() {
  const { agents, providers, openAgentIds, initialized } = useWorkspace()
  const { settings, updateSettings } = useEditorSettings()
  const [dialog, setDialog] = useState<WorkspaceDialog>(null)

  const closeDialog = useCallback(() => setDialog(null), [])
  const dialogs = useMemo<WorkspaceDialogActions>(
    () => ({
      openCreate: () => setDialog({ kind: 'create' }),
      openPresets: () => setDialog({ kind: 'presets' }),
      openUsage: () => setDialog({ kind: 'usage' }),
      openSettings: () => setDialog({ kind: 'settings' }),
      openFiles: (agent) => setDialog({ kind: 'files', agentId: agent.id }),
      openConfig: (agent) => setDialog({ kind: 'config', agentId: agent.id }),
      openCacheHeartbeat: (agent) => setDialog({ kind: 'heartbeat', agentId: agent.id }),
    }),
    [],
  )

  useMonacoPreload(initialized)

  const openAgents = useMemo(
    () =>
      openAgentIds.flatMap((id) => {
        const agent = agents.find((item) => item.id === id)
        return agent ? [agent] : []
      }),
    [agents, openAgentIds],
  )

  return (
    <div className="workspace-app">
      <Sidebar dialogs={dialogs} />

      <main className="workspace-main">
        {!initialized ? (
          <div className="workspace-loading">
            <Spinner className="size-5" />
            <p>正在恢复工作区…</p>
          </div>
        ) : openAgents.length === 0 ? (
          <Welcome onCreate={dialogs.openCreate} onPresets={dialogs.openPresets} />
        ) : (
          <div className="agent-panes">
            {openAgents.map((agent) => (
              <AgentPanel key={agent.id} agent={agent} providers={providers} settings={settings} onOpenFiles={dialogs.openFiles} />
            ))}
          </div>
        )}
      </main>

      <WorkspaceDialogs dialog={dialog} onClose={closeDialog} settings={settings} onSettingsChange={updateSettings} />
      <ToastRegion />
    </div>
  )
}
