import { describe, expect, it } from 'vitest'

import { parentDirectory } from './paths'

describe('parentDirectory', () => {
  it('returns the containing directory', () => {
    expect(parentDirectory('C:\\work\\project\\main.rs')).toBe('C:\\work\\project')
    expect(parentDirectory('/src/main.rs')).toBe('/src')
  })

  it('keeps the separator on roots', () => {
    expect(parentDirectory('C:\\main.rs')).toBe('C:\\')
    expect(parentDirectory('/main.rs')).toBe('/')
  })

  it('returns null for roots and bare names', () => {
    expect(parentDirectory('C:\\')).toBeNull()
    expect(parentDirectory('/')).toBeNull()
    expect(parentDirectory('main.rs')).toBeNull()
  })
})
