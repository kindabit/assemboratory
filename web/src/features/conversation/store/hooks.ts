import {
  useCallback,
  useEffect,
  useRef,
  useSyncExternalStore,
} from 'react'

import type { ConversationState } from '../model'
import type { ConversationStore } from './conversationStore'

export type ConversationSelector<T> = (state: ConversationState) => T

/**
 * 带 selector 的 `useSyncExternalStore`。
 *
 * 选中的值通过 `isEqual` 比较（默认 `Object.is`），值未变化时不会触发
 * 组件重渲染。因此 UI 可以只订阅 `messages` 或 `live`，而不会因为
 * 每帧 TPS/连接状态变化重渲染整棵树。
 */
export function useConversationSelector<T>(
  store: ConversationStore,
  selector: ConversationSelector<T>,
  isEqual: (left: T, right: T) => boolean = Object.is,
): T {
  const cacheRef = useRef<{
    snapshot: ConversationState
    selector: ConversationSelector<T>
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

/** 订阅完整快照；只在真正需要跨字段组合时使用。 */
export function useConversationSnapshot(
  store: ConversationStore,
): ConversationState {
  return useConversationSelector(store, (state) => state)
}

export function useConversationMessages(
  store: ConversationStore,
): ConversationState['messages'] {
  return useConversationSelector(store, (state) => state.messages)
}

/** 只订阅消息版本号；用于在消息数组之外做轻量判断。 */
export function useConversationMessageVersion(
  store: ConversationStore,
): number {
  return useConversationSelector(
    store,
    (state) => state.messageVersion,
  )
}

export function useConversationLive(
  store: ConversationStore,
): ConversationState['live'] {
  return useConversationSelector(store, (state) => state.live)
}

export function useConversationConnection(
  store: ConversationStore,
): Pick<ConversationState, 'connection' | 'connectionError'> {
  return useConversationSelector(
    store,
    (state) => ({
      connection: state.connection,
      connectionError: state.connectionError,
    }),
    (left, right) =>
      left.connection === right.connection &&
      left.connectionError === right.connectionError,
  )
}

export function useConversationHistory(
  store: ConversationStore,
): ConversationState['history'] {
  return useConversationSelector(store, (state) => state.history)
}

/**
 * 组件挂载/卸载时维护引用计数。StrictMode 的“挂载 → 卸载 → 再挂载”
 * 会在同一轮事件循环内 retain → release → retain，延迟关闭的定时器
 * 被第二次 retain 取消，不会建立第二条有效连接。
 */
export function useConversationStore(
  store: ConversationStore,
): ConversationStore {
  useEffect(() => {
    store.retain()
    return () => {
      store.release()
    }
  }, [store])
  return store
}

/** 组合生命周期与完整快照订阅。 */
export function useConversation(
  store: ConversationStore,
): ConversationState {
  useConversationStore(store)
  return useConversationSnapshot(store)
}
