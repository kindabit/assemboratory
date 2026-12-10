import { useSyncExternalStore } from 'react'

import type { AgentTreeSnapshot, AgentTreeStore } from './agentTreeStore'

export function useAgentTreeSnapshot(
  store: AgentTreeStore,
): AgentTreeSnapshot {
  return useSyncExternalStore(
    store.subscribe,
    store.getSnapshot,
    store.getSnapshot,
  )
}

export function useAgentCollapsed(
  store: AgentTreeStore,
): ReadonlySet<string> {
  return useSyncExternalStore(
    store.subscribe,
    () => store.getSnapshot().collapsedIds,
    () => store.getSnapshot().collapsedIds,
  )
}
