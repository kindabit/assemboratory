import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { CreateAgentDialog } from '../CreateAgentDialog'
import { createAgent, listDirectory } from '@/lib/api'
import type { Agent, AgentPreset, DirectoryListing } from '@/types/contract'

vi.mock('@/lib/api', () => ({ listDirectory: vi.fn(), createAgent: vi.fn() }))

const mockedListDirectory = vi.mocked(listDirectory)
const mockedCreateAgent = vi.mocked(createAgent)

const presets: AgentPreset[] = [
  { name: '通用', description: '默认预设' } as AgentPreset,
  { name: '审查', description: '代码审查' } as AgentPreset,
]

const createdAgent = { id: 'agent-1', name: '代码审查', cwd: 'C:\\' } as Agent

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

function renderDialog(options: { open?: boolean; onOpenChange?: (open: boolean) => void } = {}) {
  const onOpenChange = options.onOpenChange ?? vi.fn()
  const onCreated = vi.fn()
  const result = render(
    <CreateAgentDialog
      open={options.open ?? true}
      onOpenChange={onOpenChange}
      presets={presets}
      onCreated={onCreated}
    />,
  )
  return { ...result, onOpenChange, onCreated }
}

async function chooseDriveRoot() {
  fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))
  const selectCurrent = screen.getByRole('button', { name: '选择当前目录' })
  await waitFor(() => expect(selectCurrent).toBeEnabled())
  fireEvent.click(selectCurrent)
}

beforeEach(() => {
  mockedListDirectory.mockReset()
  mockedCreateAgent.mockReset()
  mockedListDirectory.mockImplementation(async (path) => (path === null ? roots : driveRoot))
})

describe('CreateAgentDialog', () => {
  it('keeps creating disabled until a name, preset and cwd are present', async () => {
    renderDialog()
    const submit = screen.getByRole('button', { name: '创建并打开' })
    expect(submit).toBeDisabled()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '代码审查' } })
    expect(submit).toBeDisabled()

    await chooseDriveRoot()
    expect(screen.getByTestId('selected-cwd')).toHaveTextContent('C:\\')
    expect(submit).toBeEnabled()
  })

  it('creates with the selected preset and cwd, then reports and closes', async () => {
    mockedCreateAgent.mockResolvedValue(createdAgent)
    const { onOpenChange, onCreated } = renderDialog()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '  代码审查  ' } })
    fireEvent.change(screen.getByLabelText('Agent 预设'), { target: { value: '审查' } })
    await chooseDriveRoot()

    fireEvent.click(screen.getByRole('button', { name: '创建并打开' }))

    await waitFor(() => {
      expect(mockedCreateAgent).toHaveBeenCalledExactlyOnceWith({
        name: '代码审查',
        preset: '审查',
        cwd: 'C:\\',
      })
    })
    expect(onCreated).toHaveBeenCalledExactlyOnceWith(createdAgent)
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false)
  })

  it('keeps the form and shows the error when creation fails', async () => {
    mockedCreateAgent.mockRejectedValue(new Error('预设已被删除'))
    const { onOpenChange, onCreated } = renderDialog()

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '代码审查' } })
    await chooseDriveRoot()
    fireEvent.click(screen.getByRole('button', { name: '创建并打开' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('预设已被删除')
    expect(screen.getByLabelText('名称')).toHaveValue('代码审查')
    expect(screen.getByTestId('selected-cwd')).toHaveTextContent('C:\\')
    expect(onCreated).not.toHaveBeenCalled()
    expect(onOpenChange).not.toHaveBeenCalledWith(false)
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeEnabled()
  })

  it('explains when no presets are available', () => {
    render(
      <CreateAgentDialog open onOpenChange={vi.fn()} presets={[]} />,
    )
    expect(screen.getByText('请先创建一个 Agent 预设。')).toBeInTheDocument()
    expect(screen.getByLabelText('Agent 预设')).toBeDisabled()
    expect(screen.getByRole('button', { name: '创建并打开' })).toBeDisabled()
  })

  it('starts from a clean draft each time it is reopened', async () => {
    const onOpenChange = vi.fn()
    const { rerender } = render(
      <CreateAgentDialog open onOpenChange={onOpenChange} presets={presets} />,
    )

    fireEvent.change(screen.getByLabelText('名称'), { target: { value: '草稿' } })
    await chooseDriveRoot()

    rerender(<CreateAgentDialog open={false} onOpenChange={onOpenChange} presets={presets} />)
    rerender(<CreateAgentDialog open onOpenChange={onOpenChange} presets={presets} />)

    await waitFor(() => expect(screen.getByLabelText('名称')).toHaveValue(''))
    expect(screen.getByTestId('selected-cwd')).toHaveTextContent('尚未选择')
  })
})
