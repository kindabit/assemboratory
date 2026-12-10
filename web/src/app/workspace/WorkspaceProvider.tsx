import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { createDefaultWorkspaceDependencies, useWorkspace as useWorkspaceLifecycle, WorkspaceStore } from '@/app/store'
import { ConversationStore } from '@/features/conversation/store'
import { listPresets, listProviders } from '@/lib/api'
import type { Agent, AgentPreset, Provider } from '@/types/contract'
import type { ToastItem } from '../components/ToastRegion'

interface WorkspaceContextValue {
  agents: readonly Agent[]
  providers: readonly Provider[]
  presets: readonly AgentPreset[]
  openAgentIds: readonly string[]
  initialized: boolean
  serverConnection: 'connecting' | 'connected' | 'reconnecting' | 'offline'
  toasts: ToastItem[]
  openAgent(agentId: string): void
  closeAgent(agentId: string): void
  upsertAgent(agent: Agent): void
  getConversation(agentId: string): ConversationStore
  refreshPresets(): Promise<void>
  refreshProviders(): Promise<void>
  notify(message: string, error?: boolean): void
  dismissToast(id: number): void
}

const WorkspaceContext = createContext<WorkspaceContextValue | null>(null)

export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const [workspace] = useState(() => new WorkspaceStore(createDefaultWorkspaceDependencies()))
  const state = useWorkspaceLifecycle(workspace)
  const [toasts, setToasts] = useState<ToastItem[]>([])
  const toastSequence = useRef(0)
  const toastTimers = useRef(new Map<number, number>())

  const dismissToast = useCallback((id: number) => {
    const timer = toastTimers.current.get(id)
    if (timer !== undefined) window.clearTimeout(timer)
    toastTimers.current.delete(id)
    setToasts((items) => items.filter((item) => item.id !== id))
  }, [])
  const notify = useCallback((message: string, error = false) => {
    toastSequence.current += 1
    const id = toastSequence.current
    setToasts((items) => [...items.slice(-3), { id, message, error }])
    toastTimers.current.set(id, window.setTimeout(() => dismissToast(id), error ? 7000 : 3500))
  }, [dismissToast])

  const openAgent = useCallback((agentId: string) => { workspace.openAgent(agentId) }, [workspace])
  const closeAgent = useCallback((agentId: string) => { workspace.closeAgent(agentId) }, [workspace])
  const upsertAgent = useCallback((agent: Agent) => { workspace.upsertAgent(agent) }, [workspace])
  const getConversation = useCallback((agentId: string) => workspace.ensureConversation(agentId), [workspace])
  const refreshProviders = useCallback(async () => {
    try { workspace.setProviders(await listProviders()) }
    catch (error) { notify(`Provider 加载失败：${error instanceof Error ? error.message : String(error)}`, true) }
  }, [notify, workspace])
  const refreshPresets = useCallback(async () => {
    try { workspace.setPresets(await listPresets()) }
    catch (error) { notify(`预设加载失败：${error instanceof Error ? error.message : String(error)}`, true) }
  }, [notify, workspace])

  useEffect(() => () => {
    for (const timer of toastTimers.current.values()) window.clearTimeout(timer)
  }, [])

  const value = useMemo<WorkspaceContextValue>(() => ({
    agents: state.agents,
    providers: state.providers,
    presets: state.presets,
    openAgentIds: state.openAgentIds,
    initialized: state.initStatus === 'ready' || state.initStatus === 'error',
    serverConnection: state.serverConnection === 'idle' ? 'connecting' : state.serverConnection,
    toasts,
    openAgent, closeAgent, upsertAgent, getConversation, refreshPresets, refreshProviders, notify, dismissToast,
  }), [state, toasts, openAgent, closeAgent, upsertAgent, getConversation, refreshPresets, refreshProviders, notify, dismissToast])

  return <WorkspaceContext.Provider value={value}>{children}</WorkspaceContext.Provider>
}

export function useWorkspace() {
  const value = useContext(WorkspaceContext)
  if (!value) throw new Error('useWorkspace must be used within WorkspaceProvider')
  return value
}
