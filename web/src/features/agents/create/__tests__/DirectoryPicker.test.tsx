import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { DirectoryPicker } from '../DirectoryPicker'
import { listDirectory } from '@/lib/api'
import type { DirectoryListing } from '@/types/contract'

vi.mock('@/lib/api', () => ({ listDirectory: vi.fn() }))

const mockedListDirectory = vi.mocked(listDirectory)

function listing(overrides: Partial<DirectoryListing> = {}): DirectoryListing {
  return {
    currentPath: null,
    parentPath: null,
    canGoUp: false,
    directories: [],
    files: [],
    ...overrides,
  }
}

const roots = listing({
  currentPath: null,
  directories: [
    { name: 'C:\\', path: 'C:\\' },
    { name: 'D:\\', path: 'D:\\' },
  ],
})

const driveRoot = listing({
  currentPath: 'C:\\',
  parentPath: null,
  canGoUp: true,
  directories: [{ name: 'work', path: 'C:\\work' }],
  files: [{ name: 'readme.txt', path: 'C:\\readme.txt' }],
})

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

beforeEach(() => {
  mockedListDirectory.mockReset()
})

describe('DirectoryPicker', () => {
  it('starts from the virtual root and disables selecting there', async () => {
    mockedListDirectory.mockResolvedValue(roots)
    const onSelect = vi.fn()
    render(<DirectoryPicker selectedPath={null} onSelect={onSelect} />)

    expect(await screen.findByRole('button', { name: 'C:\\' })).toBeInTheDocument()
    expect(mockedListDirectory).toHaveBeenCalledTimes(1)
    expect(mockedListDirectory).toHaveBeenCalledWith(null)
    expect(screen.getByRole('button', { name: '选择当前目录' })).toBeDisabled()
    expect(screen.getByRole('button', { name: '上级' })).toBeDisabled()
    expect(onSelect).not.toHaveBeenCalled()
  })

  it('navigates into a drive, back to the virtual root, and selects only on demand', async () => {
    mockedListDirectory.mockImplementation(async (path) => (path === null ? roots : driveRoot))
    const onSelect = vi.fn()
    render(<DirectoryPicker selectedPath={'D:\\已选'} onSelect={onSelect} />)

    fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))
    expect(mockedListDirectory).toHaveBeenLastCalledWith('C:\\')

    // 浏览不会改变已选 cwd。
    expect(screen.getByTitle('D:\\已选')).toBeInTheDocument()
    expect(onSelect).not.toHaveBeenCalled()

    const selectCurrent = await screen.findByRole('button', { name: '选择当前目录' })
    await waitFor(() => expect(selectCurrent).toBeEnabled())
    fireEvent.click(selectCurrent)
    expect(onSelect).toHaveBeenCalledExactlyOnceWith('C:\\')

    const up = screen.getByRole('button', { name: '上级' })
    expect(up).toBeEnabled()
    fireEvent.click(up)
    // 盘符根的 parentPath 为 null，但 canGoUp 让它回到虚拟根。
    expect(mockedListDirectory).toHaveBeenLastCalledWith(null)
  })

  it('shows files without letting them be clicked', async () => {
    mockedListDirectory.mockImplementation(async (path) => (path === null ? roots : driveRoot))
    render(<DirectoryPicker selectedPath={null} onSelect={vi.fn()} />)

    fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))
    const file = await screen.findByText('readme.txt')
    expect(file.closest('button')).toBeNull()
    expect(file.closest('[aria-disabled="true"]')).not.toBeNull()
    expect(screen.queryByRole('button', { name: 'readme.txt' })).toBeNull()
  })

  it('keeps only the newest directory response', async () => {
    const pendingC = deferred<DirectoryListing>()
    const pendingD = deferred<DirectoryListing>()
    mockedListDirectory.mockImplementation((path) => {
      if (path === null) return Promise.resolve(roots)
      if (path === 'C:\\') return pendingC.promise
      if (path === 'D:\\') return pendingD.promise
      return Promise.reject(new Error(`unexpected path ${path}`))
    })

    render(<DirectoryPicker selectedPath={null} onSelect={vi.fn()} />)
    fireEvent.click(await screen.findByRole('button', { name: 'C:\\' }))
    fireEvent.click(screen.getByRole('button', { name: 'D:\\' }))

    pendingD.resolve(
      listing({
        currentPath: 'D:\\',
        canGoUp: true,
        directories: [{ name: 'newer', path: 'D:\\newer' }],
      }),
    )
    expect(await screen.findByText('newer')).toBeInTheDocument()

    // 旧响应晚到，必须被丢弃。
    pendingC.resolve(
      listing({
        currentPath: 'C:\\',
        canGoUp: true,
        directories: [{ name: 'stale', path: 'C:\\stale' }],
      }),
    )
    await waitFor(() => expect(screen.queryByText('stale')).toBeNull())
    expect(screen.getByText('newer')).toBeInTheDocument()
  })

  it('shows a retry action for failed listings and reloads the same path', async () => {
    mockedListDirectory
      .mockRejectedValueOnce(new Error('权限不足'))
      .mockResolvedValueOnce(roots)

    render(<DirectoryPicker selectedPath={null} onSelect={vi.fn()} />)

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('权限不足')
    fireEvent.click(screen.getByRole('button', { name: /重试/ }))

    expect(await screen.findByRole('button', { name: 'C:\\' })).toBeInTheDocument()
    expect(mockedListDirectory).toHaveBeenCalledTimes(2)
    expect(mockedListDirectory).toHaveBeenLastCalledWith(null)
    expect(screen.queryByRole('alert')).toBeNull()
  })
})
