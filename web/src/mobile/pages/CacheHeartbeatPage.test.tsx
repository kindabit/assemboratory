import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, screen, waitFor } from '@testing-library/react'

import type { WorkspaceStoreDependencies } from '@/app/store'
import { toggleCacheHeartbeat } from '@/lib/api'
import { createFakeWorkspace, makeAgent, renderMobilePage, type FakeWorkspace } from '@/test/mobile'

import CacheHeartbeatPage from './CacheHeartbeatPage'

const { injected } = vi.hoisted(() => ({ injected: { current: null as WorkspaceStoreDependencies | null } }))

vi.mock('@/app/store', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/app/store')>()),
  createDefaultWorkspaceDependencies: () => injected.current,
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  toggleCacheHeartbeat: vi.fn(),
}))

const mockedToggle = vi.mocked(toggleCacheHeartbeat)
const HOUR = 60 * 60 * 1_000

let workspace: FakeWorkspace

async function renderHeartbeat() {
  const result = renderMobilePage(<CacheHeartbeatPage agentId="agent-1" />)
  await waitFor(() => expect(workspace.serverEvents.connections).toHaveLength(1))
  workspace.serverEvents.connections[0].resolveReady()
  await screen.findByRole('button', { name: '保存保活设置' })
  return result
}

function setAgent(overrides: Parameters<typeof makeAgent>[0]) {
  workspace = createFakeWorkspace({ agents: [makeAgent({ id: 'agent-1', name: '代码审查', cacheHeartbeatInterval: 5, cacheHeartbeatMinimalContext: 1000, ...overrides })] })
  injected.current = workspace.dependencies
}

beforeEach(() => {
  window.history.replaceState(null, '', '/mobile/agents/agent-1/heartbeat')
  mockedToggle.mockReset()
  setAgent({ maxCacheHeartbeatTime: null })
})

describe('CacheHeartbeatPage', () => {
  it('reports an unset heartbeat and saves a duration as an absolute deadline', async () => {
    mockedToggle.mockResolvedValue(makeAgent({ id: 'agent-1' }))
    await renderHeartbeat()

    expect(screen.getByText('未设置')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '6 小时' }))
    const before = Date.now()
    fireEvent.click(screen.getByRole('button', { name: '保存保活设置' }))

    await waitFor(() => expect(mockedToggle).toHaveBeenCalledTimes(1))
    const [agentId, deadline] = mockedToggle.mock.calls[0]
    expect(agentId).toBe('agent-1')
    expect(deadline).toBeGreaterThanOrEqual(before + 6 * HOUR)
    expect(deadline).toBeLessThanOrEqual(Date.now() + 6 * HOUR)
    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/agent-1'))
  })

  it('keeps the original deadline when the input was not edited', async () => {
    const deadline = Date.now() + 5 * HOUR
    mockedToggle.mockResolvedValue(makeAgent({ id: 'agent-1', maxCacheHeartbeatTime: deadline }))
    setAgent({ maxCacheHeartbeatTime: deadline })
    await renderHeartbeat()

    expect(screen.getByText(/已设置，剩余约 5 小时/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: '保存保活设置' }))

    await waitFor(() => expect(mockedToggle).toHaveBeenCalledExactlyOnceWith('agent-1', deadline))
  })

  it('turns the heartbeat off when the duration is 0', async () => {
    mockedToggle.mockResolvedValue(makeAgent({ id: 'agent-1' }))
    setAgent({ maxCacheHeartbeatTime: Date.now() + 5 * HOUR })
    await renderHeartbeat()

    fireEvent.click(screen.getByRole('button', { name: '关闭' }))
    fireEvent.click(screen.getByRole('button', { name: '保存保活设置' }))

    await waitFor(() => expect(mockedToggle).toHaveBeenCalledExactlyOnceWith('agent-1', null))
  })

  it('shows the error and keeps the input when saving fails', async () => {
    mockedToggle.mockRejectedValue(new Error('Agent 已归档'))
    await renderHeartbeat()

    fireEvent.change(screen.getByLabelText('保活时长（小时，留空或 0 关闭）'), { target: { value: '3' } })
    fireEvent.click(screen.getByRole('button', { name: '保存保活设置' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Agent 已归档')
    expect(screen.getByLabelText('保活时长（小时，留空或 0 关闭）')).toHaveValue(3)
  })
})
