import { createInitialConversationState, type ConversationState } from '@/features/conversation/model'
import type { ExternalStore } from '@/lib/useStoreSelector'
import { useStoreSelector } from '@/lib/useStoreSelector'

import { useWorkspace } from './workspaceContext'

const NO_CONVERSATION_STATE = createInitialConversationState('')

/** 没有会话 store 时使用的空快照；`getSnapshot` 必须返回稳定引用。 */
const NO_CONVERSATION: ExternalStore<ConversationState> = {
  subscribe: () => () => undefined,
  getSnapshot: () => NO_CONVERSATION_STATE,
}

/**
 * Agent 是否有尚未结束的异步工具。
 *
 * 只有打开过分屏的 Agent 才有会话 store；其余 Agent 没有订阅来源，一律视为没有。
 */
export function useHasPendingTools(agentId: string): boolean {
  const { workspace } = useWorkspace()
  const store = workspace.getConversation(agentId) ?? NO_CONVERSATION
  return useStoreSelector(store, (state) => state.asyncToolCalls.length > 0)
}
