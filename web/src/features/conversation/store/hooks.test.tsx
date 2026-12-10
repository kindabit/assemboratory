// @vitest-environment jsdom

import { StrictMode } from 'react'
import type { ReactNode } from 'react'
import { renderHook, waitFor } from '@testing-library/react'
import { describe, expect, it } from 'vitest'

import type { AgentEvent } from '@/types/contract'

import { ConversationStore } from './conversationStore'
import { FrameScheduler } from './frameScheduler'
import { useConversationStore } from './hooks'
import {
  FakeConnector,
  FakeTimer,
  ManualFrameDriver,
  snapshot,
} from '@/test/fakes'

function wrapper({ children }: { children: ReactNode }) {
  return <StrictMode>{children}</StrictMode>
}

describe('useConversationStore', () => {
  it('StrictMode 重复挂载不会建立第二条有效连接', async () => {
    const connector = new FakeConnector<AgentEvent>()
    const timer = new FakeTimer()
    const driver = new ManualFrameDriver()
    const scheduler = new FrameScheduler(driver)
    const store = new ConversationStore('agent', {
      getSnapshot: async () => snapshot(),
      getHistory: async () => [],
      connectAgentEvents: (_agentId, handlers) =>
        connector.connect(handlers),
      scheduler,
      timer,
      now: () => driver.nowValue,
      idleDisposeMs: 250,
    })

    const view = renderHook(() => useConversationStore(store), {
      wrapper,
    })
    await waitFor(() => {
      expect(connector.connections).toHaveLength(1)
    })
    expect(connector.connections[0]?.closed).toBe(false)

    view.unmount()
    expect(timer.pendingCount).toBe(1)
    timer.advance(250)
    expect(store.getSnapshot().connection).toBe('offline')
  })
})
