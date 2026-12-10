import { createContext, useContext } from 'react'

import type { ConnectionStatus } from '@/components/ui'
import type { WorkspaceStore } from '@/app/store'
import type { Agent, AgentPreset, Provider } from '@/types/contract'

export interface WorkspaceContextValue {
  /** 工作区 store：打开/关闭分屏、更新 Agent、获取会话 store 都通过它。 */
  workspace: WorkspaceStore
  agents: readonly Agent[]
  providers: readonly Provider[]
  presets: readonly AgentPreset[]
  openAgentIds: readonly string[]
  /** 首次同步完成（成功或失败）后为 true。 */
  initialized: boolean
  serverConnection: ConnectionStatus
}

export const WorkspaceContext = createContext<WorkspaceContextValue | null>(null)

export function useWorkspace(): WorkspaceContextValue {
  const value = useContext(WorkspaceContext)
  if (value === null) {
    throw new Error('useWorkspace 必须在 WorkspaceProvider 内使用')
  }
  return value
}
