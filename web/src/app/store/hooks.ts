import { useEffect } from 'react'

import type { WorkspaceStore } from './workspaceStore'

/**
 * 挂载期间 retain，卸载后 release。
 * StrictMode 的重复挂载由 store 的延迟销毁合并，不会建立两条服务器事件流。
 */
export function useWorkspaceLifecycle(store: WorkspaceStore): void {
  useEffect(() => {
    store.retain()
    return () => {
      store.release()
    }
  }, [store])
}
