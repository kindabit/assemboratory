import { describe, expect, it } from 'vitest'

import {
  directoryLabel,
  fileNameFromPath,
  isContentDirty,
} from './paths'

describe('fileNameFromPath', () => {
  it('handles unix and windows separators', () => {
    expect(fileNameFromPath('/srv/app/main.rs')).toBe('main.rs')
    expect(fileNameFromPath('C:\\work\\web\\App.tsx')).toBe('App.tsx')
    expect(fileNameFromPath('C:\\work\\web\\App.tsx\\')).toBe('App.tsx')
  })

  it('keeps filesystem roots intact', () => {
    expect(fileNameFromPath('/')).toBe('/')
    expect(fileNameFromPath('C:\\')).toBe('C:\\')
  })

  it('returns a plain file name unchanged', () => {
    expect(fileNameFromPath('README.md')).toBe('README.md')
  })
})

describe('directoryLabel', () => {
  it('labels the virtual root', () => {
    expect(directoryLabel(null)).toBe('文件系统根目录')
    expect(directoryLabel('D:\\project')).toBe('D:\\project')
  })
})

describe('isContentDirty', () => {
  it('compares editor content with the saved baseline', () => {
    expect(isContentDirty('a\nb', 'a\nb')).toBe(false)
    expect(isContentDirty('a\r\nb', 'a\nb')).toBe(true)
    expect(isContentDirty('', '')).toBe(false)
  })
})
