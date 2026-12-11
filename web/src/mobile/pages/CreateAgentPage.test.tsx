import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, screen, waitFor } from '@testing-library/react'

import type { WorkspaceStoreDependencies } from '@/app/store'
import { createAgent, listDirectory } from '@/lib/api'
import { createFakeWorkspace, makeAgent, makePreset, renderMobilePage, type FakeWorkspace } from '@/test/mobile'
import type { DirectoryListing } from '@/types/contract'

import { CreateAgentPage } from './CreateAgentPage'

const { injected } = vi.hoisted(() => ({ injected: { current: null as WorkspaceStoreDependencies | null } }))

vi.mock('@/app/store', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/app/store')>()),
  createDefaultWorkspaceDependencies: () => injected.current,
}))
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  listDirectory: vi.fn(),
  createAgent: vi.fn(),
}))

const mockedListDirectory = vi.mocked(listDirectory)
const mockedCreateAgent = vi.mocked(createAgent)

const roots: DirectoryListing = {
  currentPath: null,
  parentPath: null,
  canGoUp: false,
  directories: [{ name: 'C:\\', path: 'C:\\' }],
  files: [],
}

const driveRoot: DirectoryListing = {
  currentPath: 'C:\\',
  parentPath: null,
  canGoUp: true,
  directories: [{ name: 'work', path: 'C:\\work' }],
  files: [{ name: 'readme.txt', path: 'C:\\readme.txt' }],
}

const work: DirectoryListing = {
  currentPath: 'C:\\work',
  parentPath: 'C:\\',
  canGoUp: true,
  directories: [],
  files: [{ name: 'main.rs', path: 'C:\\work\\main.rs' }],
}

let workspace: FakeWorkspace

async function renderForm() {
  const result = renderMobilePage(<CreateAgentPage />)
  await waitFor(() => expect(workspace.serverEvents.connections).toHaveLength(1))
  workspace.serverEvents.connections[0].resolveReady()
  await screen.findByText('通用')
  return result
}

async function chooseWorkingDirectory() {
  fireEvent.click(screen.getByRole('button', { name: /选择工作目录/ }))
  fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))
  fireEvent.click(await screen.findByRole('button', { name: 'work' }))
  const select = screen.getByRole('button', { name: '选择此目录' })
  await waitFor(() => expect(select).toBeEnabled())
  fireEvent.click(select)
}

beforeEach(() => {
  window.history.replaceState(null, '', '/mobile/new')
  mockedListDirectory.mockReset()
  mockedCreateAgent.mockReset()
  mockedListDirectory.mockImplementation(async (path) => (path === null ? roots : path === 'C:\\' ? driveRoot : work))
  workspace = createFakeWorkspace({ presets: [makePreset(), makePreset({ name: '审查', description: '代码审查' })] })
  injected.current = workspace.dependencies
})

describe('CreateAgentPage', () => {
  it('keeps submitting disabled until a name, preset and cwd are present', async () => {
    await renderForm()
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeDisabled()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '代码审查' } })
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeDisabled()

    await chooseWorkingDirectory()
    // 选择目录期间表单已卸载，这里重新查询提交按钮。
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeEnabled()
  })

  it('only offers folders when picking a working directory', async () => {
    await renderForm()

    fireEvent.click(screen.getByRole('button', { name: /选择工作目录/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))

    expect(await screen.findByRole('button', { name: 'work' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'readme.txt' })).not.toBeInTheDocument()
  })

  it('creates with the selected preset and cwd, then opens the conversation', async () => {
    const created = makeAgent({ id: 'agent-9', name: '代码审查' })
    mockedCreateAgent.mockResolvedValue(created)
    await renderForm()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '  代码审查  ' } })
    fireEvent.click(screen.getByRole('button', { name: /通用/ }))
    fireEvent.click(await screen.findByRole('radio', { name: /审查/ }))
    await chooseWorkingDirectory()
    fireEvent.click(screen.getByRole('button', { name: '创建并打开' }))

    await waitFor(() => {
      expect(mockedCreateAgent).toHaveBeenCalledExactlyOnceWith({ name: '代码审查', preset: '审查', cwd: 'C:\\work' })
    })
    await waitFor(() => expect(window.location.pathname).toBe('/mobile/agents/agent-9'))
  })

  it('keeps the form and shows the error when creation fails', async () => {
    mockedCreateAgent.mockRejectedValue(new Error('预设已被删除'))
    await renderForm()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '代码审查' } })
    await chooseWorkingDirectory()
    fireEvent.click(screen.getByRole('button', { name: '创建并打开' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('预设已被删除')
    expect(screen.getByLabelText('名称')).toHaveValue('代码审查')
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeEnabled()
  })

  it('explains when no presets are available', async () => {
    workspace = createFakeWorkspace()
    injected.current = workspace.dependencies
    const result = renderMobilePage(<CreateAgentPage />)
    await waitFor(() => expect(workspace.serverEvents.connections).toHaveLength(1))
    workspace.serverEvents.connections[0].resolveReady()

    expect(await screen.findByText('没有可用的预设')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeDisabled()
    result.unmount()
  })
})
