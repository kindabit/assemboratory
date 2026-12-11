import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, screen, waitFor } from '@testing-library/react'

import type { WorkspaceStoreDependencies } from '@/app/store'
import { createFakeWorkspace, makeAgent, renderMobilePage, type FakeWorkspace } from '@/test/mobile'

import { AgentListPage } from './AgentListPage'

const { injected } = vi.hoisted(() => ({ injected: { current: null as WorkspaceStoreDependencies | null } }))

vi.mock('@/app/store', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/app/store')>()),
  createDefaultWorkspaceDependencies: () => injected.current,
}))

let workspace: FakeWorkspace

async function renderList() {
  const result = renderMobilePage(<AgentListPage />)
  await waitFor(() => expect(workspace.serverEvents.connections).toHaveLength(1))
  workspace.serverEvents.connections[0].resolveReady()
  return result
}

beforeEach(() => {
  window.history.replaceState(null, '', '/mobile')
  workspace = createFakeWorkspace({
    agents: [makeAgent({ id: 'agent-1', name: '代码审查' }), makeAgent({ id: 'agent-2', name: '写作', parentId: 'agent-1', actorState: 'Running' })],
  })
  injected.current = workspace.dependencies
})

describe('AgentListPage', () => {
  it('lists agents with their state and working directory', async () => {
    await renderList()

    expect(await screen.findByText('代码审查')).toBeInTheDocument()
    expect(screen.getByText('写作')).toBeInTheDocument()
    expect(screen.getByText('待命')).toBeInTheDocument()
    expect(screen.getByText('运行中')).toBeInTheDocument()
    expect(screen.getAllByText('C:\\work')).toHaveLength(2)
    expect(screen.getByText('2 个 Agent')).toBeInTheDocument()
  })

  it('opens the conversation of the tapped agent', async () => {
    await renderList()

    fireEvent.click(await screen.findByRole('button', { name: /^代码审查 待命/ }))

    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/agent-1'))
  })

  it('opens the agent settings from the card and navigates to the configuration', async () => {
    await renderList()

    fireEvent.click(await screen.findByRole('button', { name: '代码审查 的更多操作' }))
    fireEvent.click(await screen.findByRole('button', { name: /配置模型与网络/ }))

    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/agent-1/config'))
  })

  it('explains an empty workspace and links to the create page', async () => {
    workspace = createFakeWorkspace()
    injected.current = workspace.dependencies
    await renderList()

    expect(await screen.findByText('还没有 Agent')).toBeInTheDocument()
    // 空状态与底部操作栏各有一个“新建 Agent”，点哪个效果都一样。
    fireEvent.click(screen.getAllByRole('button', { name: '新建 Agent' })[0])
    await waitFor(() => expect(window.location.pathname).toBe('/mobile/new'))
  })
})
