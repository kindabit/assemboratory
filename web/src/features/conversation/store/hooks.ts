import { useEffect } from 'react'

import { useStoreSelector } from '@/lib/useStoreSelector'

import type { ConversationState } from '../model'
import type { ConversationStore } from './conversationStore'

const selectState = (state: ConversationState): ConversationState => state

/** 订阅完整的会话快照。 */
export function useConversationSnapshot(store: ConversationStore): ConversationState {
  return useStoreSelector(store, selectState)
}

/**
 * 组件挂载/卸载时维护引用计数。StrictMode 的“挂载 → 卸载 → 再挂载”
 * 会在同一轮事件循环内 retain → release → retain，延迟关闭的定时器
 * 被第二次 retain 取消，不会建立第二条有效连接。
 */
export function useConversationStore(store: ConversationStore): ConversationStore {
  useEffect(() => {
    store.retain()
    return () => {
      store.release()
    }
  }, [store])
  return store
}
