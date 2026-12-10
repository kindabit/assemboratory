import {
  getAgentHistory,
  getAgentSnapshot,
  listAgents,
  listPresets,
  listProviders,
} from '@/lib/api'
import { connectAgentEvents, connectServerEvents } from '@/lib/sse'

import { sharedFrameScheduler } from '@/features/conversation/store'

import type { WorkspaceStoreDependencies } from './workspaceStore'

/**
 * 生产依赖装配。
 *
 * store 本身只依赖接口，测试可以直接注入 fake；这里把 `lib/api` 与
 * `lib/sse` 的命名导出接到工作区/会话 store 上。
 */
export function createDefaultWorkspaceDependencies(): WorkspaceStoreDependencies {
  return {
    listProviders,
    listPresets,
    listAgents,
    getSnapshot: getAgentSnapshot,
    getHistory: getAgentHistory,
    connectAgentEvents,
    connectServerEvents,
    scheduler: sharedFrameScheduler,
  }
}
