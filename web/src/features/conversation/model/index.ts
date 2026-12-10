export {
  applyBootstrapEvents,
  applyConversationEvent,
  applyHistoryPage,
  applySnapshotToState,
  beginHistoryRequest,
  conversationMessageIds,
  failHistoryRequest,
  updateConversationState,
} from './events'
export type { HistoryPageResult } from './events'
export {
  appendMessage,
  findMessageIndex,
  hasMessage,
  isHistoryRequestCurrent,
  mergeHistoryPage,
  mergeSnapshotMessages,
  normalizeMessages,
  removeMessage,
} from './messages'
export type { SnapshotMessageMerge } from './messages'
export {
  estimateDeltaTokens,
  ThroughputWindow,
  TPS_MIN_SPAN_MS,
  TPS_WINDOW_MS,
} from './throughput'
export {
  createInitialConversationState,
  createInitialHistoryState,
  createInitialLiveState,
  HISTORY_PAGE_SIZE,
} from './types'
export type {
  ApplyEventOptions,
  ConversationConnectionStatus,
  ConversationState,
  HistoryState,
  LiveState,
  LiveToolCall,
  ReceivedAgentEvent,
} from './types'

// Agent 面板等跨 feature 组件通过会话模型读取树辅助函数。
export { hasChildAgents } from '@/features/agents/model'

