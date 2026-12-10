import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useSyncExternalStore,
} from 'react'

import type { Agent } from '@/types/contract'

import { buildAgentTreeRows } from '@/features/agents/model'
import type { AgentTreeRow } from '@/features/agents/model'
import {
  useConversationSnapshot,
} from '@/features/conversation/store'
import type { ConversationStore } from '@/features/conversation/store'

import type { WorkspaceState, WorkspaceStore } from './workspaceStore'

export type WorkspaceSelector<T> = (state: WorkspaceState) => T

/** 带 selector 的工作区订阅；选中值未变化时不重渲染。 */
export function useWorkspaceSelector<T>(
  store: WorkspaceStore,
  selector: WorkspaceSelector<T>,
  isEqual: (left: T, right: T) => boolean = Object.is,
): T {
  const cacheRef = useRef<{
    snapshot: WorkspaceState
    selector: WorkspaceSelector<T>
    value: T
  } | null>(null)

  const getSelection = useCallback((): T => {
    const snapshot = store.getSnapshot()
    const cached = cacheRef.current
    if (
      cached !== null &&
      cached.snapshot === snapshot &&
      cached.selector === selector
    ) {
      return cached.value
    }
    const value = selector(snapshot)
    if (
      cached !== null &&
      cached.selector === selector &&
      isEqual(cached.value, value)
    ) {
      cacheRef.current = {
        snapshot,
        selector,
        value: cached.value,
      }
      return cached.value
    }
    cacheRef.current = { snapshot, selector, value }
    return value
  }, [store, selector, isEqual])

  return useSyncExternalStore(
    store.subscribe,
    getSelection,
    getSelection,
  )
}

export function useWorkspaceSnapshot(
  store: WorkspaceStore,
): WorkspaceState {
  return useWorkspaceSelector(store, (state) => state)
}

/**
 * 工作区生命周期 hook。StrictMode 的重复挂载通过延迟销毁合并，
 * 不会建立两条服务器事件流。
 */
export function useWorkspaceStore(store: WorkspaceStore): WorkspaceStore {
  useEffect(() => {
    store.retain()
    return () => {
      store.release()
    }
  }, [store])
  return store
}

export function useWorkspace(store: WorkspaceStore): WorkspaceState {
  useWorkspaceStore(store)
  return useWorkspaceSnapshot(store)
}

export function useAgents(store: WorkspaceStore): readonly Agent[] {
  return useWorkspaceSelector(store, (state) => state.agents)
}

export function useOpenAgentIds(
  store: WorkspaceStore,
): readonly string[] {
  return useWorkspaceSelector(store, (state) => state.openAgentIds)
}

/**
 * 获取某个 Agent 的会话 store 并维护引用计数。组件通常只在打开的
 * 分屏中调用它；重复渲染会复用同一个 store。
 */
export function useAgentConversation(
  workspace: WorkspaceStore,
  agentId: string,
): ConversationStore {
  const store = useMemo(
    () => workspace.ensureConversation(agentId),
    [workspace, agentId],
  )
  useEffect(() => {
    store.retain()
    return () => {
      store.release()
    }
  }, [store])
  return store
}

/** 组合会话生命周期与快照订阅。 */
export function useAgentConversationSnapshot(
  workspace: WorkspaceStore,
  agentId: string,
) {
  const store = useAgentConversation(workspace, agentId)
  const snapshot = useConversationSnapshot(store)
  return { store, snapshot }
}

/** 根据工作区 Agent 列表与折叠集合计算可见树行。 */
export function useAgentTreeRows(
  store: WorkspaceStore,
  collapsedIds: ReadonlySet<string>,
): AgentTreeRow[] {
  const agents = useAgents(store)
  return useMemo(
    () => buildAgentTreeRows(agents, collapsedIds),
    [agents, collapsedIds],
  )
}
