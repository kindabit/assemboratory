import { describe, expect, it } from 'vitest'

import {
  errorMessage,
  formatReadError,
  formatWriteError,
  isHashConflict,
  isInvalidUtf8,
} from './errors'

describe('errorMessage', () => {
  it('reads Error, string and object messages', () => {
    expect(errorMessage(new Error('boom'))).toBe('boom')
    expect(errorMessage('plain')).toBe('plain')
    expect(errorMessage({ message: 'object message' })).toBe('object message')
    expect(errorMessage({})).toBe('未知错误')
    expect(errorMessage(null)).toBe('未知错误')
  })
})

describe('file error formatting', () => {
  it('detects the backend hash conflict message', () => {
    const error = new Error(
      'HTTP 400：file changed before save: /tmp/a.txt (expected a, got b)',
    )
    expect(isHashConflict(error)).toBe(true)
    expect(formatWriteError(error)).toContain('已被外部修改')
    expect(formatWriteError(error)).toContain('编辑器内容已保留')
  })

  it('keeps generic write failures actionable', () => {
    const message = formatWriteError(new Error('disk full'))
    expect(message).toContain('disk full')
    expect(message).toContain('重新读取')
  })

  it('adds a UTF-8 hint for invalid text files', () => {
    const error = new Error('HTTP 400：file is not valid UTF-8: /tmp/a.bin')
    expect(isInvalidUtf8(error)).toBe(true)
    expect(formatReadError(error)).toContain('仅支持 UTF-8')
  })

  it('does not invent a conflict for ordinary read errors', () => {
    expect(isHashConflict(new Error('not found'))).toBe(false)
    expect(formatReadError(new Error('not found'))).toBe('读取失败：not found')
  })
})
