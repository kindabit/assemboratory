import { useCallback, useRef, useSyncExternalStore } from 'react'

export interface ExternalStore<Snapshot> {
  subscribe(listener: () => void): () => void
  getSnapshot(): Snapshot
}

/**
 * 带 selector 的外部 store 订阅。
 *
 * 选中的值通过 `isEqual` 比较（默认 `Object.is`），值未变化时不会触发组件
 * 重渲染。UI 可以只订阅消息或流式状态，而不会因为每帧的 TPS、连接状态
 * 变化重渲染整棵子树。
 */
export function useStoreSelector<Snapshot, T>(
  store: ExternalStore<Snapshot>,
  selector: (snapshot: Snapshot) => T,
  isEqual: (left: T, right: T) => boolean = Object.is,
): T {
  const cacheRef = useRef<{ snapshot: Snapshot; selector: (snapshot: Snapshot) => T; value: T } | null>(null)

  const getSelection = useCallback((): T => {
    const snapshot = store.getSnapshot()
    const cached = cacheRef.current
    if (cached !== null && cached.snapshot === snapshot && cached.selector === selector) {
      return cached.value
    }
    const value = selector(snapshot)
    if (cached !== null && cached.selector === selector && isEqual(cached.value, value)) {
      cacheRef.current = { snapshot, selector, value: cached.value }
      return cached.value
    }
    cacheRef.current = { snapshot, selector, value }
    return value
  }, [store, selector, isEqual])

  return useSyncExternalStore(store.subscribe, getSelection, getSelection)
}
