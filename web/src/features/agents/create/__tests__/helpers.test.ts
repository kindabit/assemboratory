import { describe, expect, it } from 'vitest'
import type { DirectoryListing } from '@/types/contract'
import {
  canSelectLocation,
  formatDirectoryError,
  getEmptyListingMessage,
  getLocationLabel,
  getParentTarget,
  isListingEmpty,
} from '../directory'
import { formatCreateAgentError, validateCreateAgent } from '../create-agent'

function listing(overrides: Partial<DirectoryListing>): DirectoryListing {
  return {
    currentPath: null,
    parentPath: null,
    canGoUp: false,
    directories: [],
    files: [],
    ...overrides,
  }
}

describe('directory helpers', () => {
  it('labels the virtual root instead of an empty path', () => {
    expect(getLocationLabel(null)).toBe('正在读取目录…')
    expect(getLocationLabel(listing({ currentPath: null }))).toBe('选择磁盘或目录')
    expect(getLocationLabel(listing({ currentPath: 'C:\\' }))).toBe('C:\\')
  })

  it('uses canGoUp rather than parentPath to enable going up', () => {
    expect(getParentTarget(null)).toEqual({ canGoUp: false, path: null })
    expect(getParentTarget(listing({ currentPath: null, canGoUp: false }))).toEqual({
      canGoUp: false,
      path: null,
    })
    // Windows 盘符根：parentPath 为 null，但可以回到虚拟根。
    expect(getParentTarget(listing({ currentPath: 'C:\\', parentPath: null, canGoUp: true }))).toEqual({
      canGoUp: true,
      path: null,
    })
    expect(
      getParentTarget(listing({ currentPath: 'C:\\work', parentPath: 'C:\\', canGoUp: true })),
    ).toEqual({ canGoUp: true, path: 'C:\\' })
  })

  it('only allows selecting a location with a real path', () => {
    expect(canSelectLocation(null)).toBe(false)
    expect(canSelectLocation(listing({ currentPath: null }))).toBe(false)
    expect(canSelectLocation(listing({ currentPath: '/' }))).toBe(true)
  })

  it('distinguishes empty directories from a root without drives', () => {
    expect(isListingEmpty(null)).toBe(false)
    expect(isListingEmpty(listing({ currentPath: null }))).toBe(true)
    expect(getEmptyListingMessage(listing({ currentPath: null }))).toBe('没有可用的磁盘。')
    expect(getEmptyListingMessage(listing({ currentPath: 'C:\\empty' }))).toBe('此目录为空。')
    expect(
      isListingEmpty(listing({ currentPath: 'C:\\', files: [{ name: 'a.txt', path: 'C:\\a.txt' }] })),
    ).toBe(false)
  })

  it('formats unknown failures without leaking empty messages', () => {
    expect(formatDirectoryError(new Error('权限不足'))).toBe('权限不足')
    expect(formatDirectoryError('超时')).toBe('超时')
    expect(formatDirectoryError(new Error('  '))).toBe('读取目录失败，请重试。')
    expect(formatDirectoryError(undefined)).toBe('读取目录失败，请重试。')
  })
})

describe('create agent validation', () => {
  it('requires a name, a preset and a cwd', () => {
    expect(validateCreateAgent({ name: '  ', preset: 'p', cwd: 'C:\\' })).toBe('请填写 Agent 名称。')
    expect(validateCreateAgent({ name: 'a', preset: '', cwd: 'C:\\' })).toBe('请选择一个 Agent 预设。')
    expect(validateCreateAgent({ name: 'a', preset: 'p', cwd: null })).toBe('必须选择一个工作目录。')
    expect(validateCreateAgent({ name: ' a ', preset: 'p', cwd: 'C:\\' })).toBeNull()
  })

  it('formats unknown create failures', () => {
    expect(formatCreateAgentError(new Error('预设不存在'))).toBe('预设不存在')
    expect(formatCreateAgentError({})).toBe('创建 Agent 失败，请重试。')
  })
})
