import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'

import type { DirectoryListing } from '@/types/contract'
import { listDirectory } from '@/lib/api'
import { DirectoryTree } from './DirectoryTree'

vi.mock('@/lib/api', () => ({
  listDirectory: vi.fn(),
}))

const rootListing: DirectoryListing = {
  currentPath: '/root',
  parentPath: null,
  canGoUp: true,
  directories: [{ name: 'src', path: '/root/src' }],
  files: [{ name: 'README.md', path: '/root/README.md' }],
}

function childListing(): DirectoryListing {
  return {
    currentPath: '/root/src',
    parentPath: '/root',
    canGoUp: true,
    directories: [],
    files: [{ name: 'App.tsx', path: '/root/src/App.tsx' }],
  }
}

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

describe('DirectoryTree', () => {
  it('renders directories/files and reports the selected file', () => {
    const onOpenFile = vi.fn()
    render(
      <DirectoryTree
        listing={rootListing}
        selectedPath="/root/README.md"
        onOpenFile={onOpenFile}
        refreshVersion={0}
      />,
    )

    const readme = screen.getByRole('treeitem', { name: 'README.md' })
    expect(readme).toHaveAttribute('aria-selected', 'true')

    fireEvent.click(readme)
    expect(onOpenFile).toHaveBeenCalledWith('/root/README.md')
  })

  it('lazy-loads a directory on first expand and opens nested files', async () => {
    vi.mocked(listDirectory).mockResolvedValue(childListing())
    const onOpenFile = vi.fn()

    render(
      <DirectoryTree
        listing={rootListing}
        selectedPath={null}
        onOpenFile={onOpenFile}
        refreshVersion={0}
      />,
    )

    expect(listDirectory).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('treeitem', { name: 'src' }))

    expect(listDirectory).toHaveBeenCalledWith('/root/src')
    const appFile = await screen.findByRole('treeitem', { name: 'App.tsx' })
    fireEvent.click(appFile)
    expect(onOpenFile).toHaveBeenCalledWith('/root/src/App.tsx')
  })

  it('shows a retry action when a directory fails to load', async () => {
    vi.mocked(listDirectory)
      .mockRejectedValueOnce(new Error('permission denied'))
      .mockResolvedValueOnce(childListing())

    render(
      <DirectoryTree
        listing={rootListing}
        selectedPath={null}
        onOpenFile={vi.fn()}
        refreshVersion={0}
      />,
    )

    fireEvent.click(screen.getByRole('treeitem', { name: 'src' }))
    expect(await screen.findByText('permission denied')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: '重试' }))
    await waitFor(() => {
      expect(screen.getByRole('treeitem', { name: 'App.tsx' })).toBeInTheDocument()
    })
    expect(listDirectory).toHaveBeenCalledTimes(2)
  })
})
