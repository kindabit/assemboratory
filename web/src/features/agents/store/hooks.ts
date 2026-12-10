import { useSyncExternalStore } from 'react'

import type { AgentTreeStore } from './agentTreeStore'

/** 订阅折叠集合；集合本身未变化时不会重渲染。 */
export function useAgentCollapsed(store: AgentTreeStore): ReadonlySet<string> {
  return useSyncExternalStore(
    store.subscribe,
    () => store.getSnapshot().collapsedIds,
    () => store.getSnapshot().collapsedIds,
  )
}
