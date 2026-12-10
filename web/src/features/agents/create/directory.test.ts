import { describe, expect, it } from 'vitest'
import type { DirectoryListing } from '@/types/contract'
import { canSelectLocation, getEmptyListingMessage, getLocationLabel, getParentTarget, isListingEmpty } from './directory'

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
    expect(getParentTarget(listing({ currentPath: null, canGoUp: false }))).toEqual({ canGoUp: false, path: null })
    // Windows 盘符根：parentPath 为 null，但可以回到虚拟根。
    expect(getParentTarget(listing({ currentPath: 'C:\\', parentPath: null, canGoUp: true }))).toEqual({ canGoUp: true, path: null })
    expect(getParentTarget(listing({ currentPath: 'C:\\work', parentPath: 'C:\\', canGoUp: true }))).toEqual({ canGoUp: true, path: 'C:\\' })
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
    expect(isListingEmpty(listing({ currentPath: 'C:\\', files: [{ name: 'a.txt', path: 'C:\\a.txt' }] }))).toBe(false)
  })
})
