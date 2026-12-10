import { useMemo, useState, type ReactNode } from 'react'

import { createDefaultWorkspaceDependencies, useWorkspaceLifecycle, WorkspaceStore } from '@/app/store'
import type { WorkspaceState } from '@/app/store'
import { useStoreSelector } from '@/lib/useStoreSelector'
import { shallowEqual } from '@/lib/utils'

import { WorkspaceContext, type WorkspaceContextValue } from './workspaceContext'

function selectWorkspaceView(state: WorkspaceState) {
  return {
    agents: state.agents,
    providers: state.providers,
    presets: state.presets,
    openAgentIds: state.openAgentIds,
    initialized: state.initStatus === 'ready' || state.initStatus === 'error',
    serverConnection: state.serverConnection === 'idle' ? ('connecting' as const) : state.serverConnection,
  }
}

/** 创建一次工作区 store，并把它的状态与操作提供给整棵组件树。 */
export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const [workspace] = useState(() => new WorkspaceStore(createDefaultWorkspaceDependencies()))
  useWorkspaceLifecycle(workspace)
  const view = useStoreSelector(workspace, selectWorkspaceView, shallowEqual)
  const value = useMemo<WorkspaceContextValue>(() => ({ workspace, ...view }), [workspace, view])

  return <WorkspaceContext.Provider value={value}>{children}</WorkspaceContext.Provider>
}
