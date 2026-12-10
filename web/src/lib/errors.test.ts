import { describe, expect, it } from 'vitest'
import { errorMessage } from './errors'

describe('errorMessage', () => {
  it('reads Error, string and object messages', () => {
    expect(errorMessage(new Error('boom'))).toBe('boom')
    expect(errorMessage('plain')).toBe('plain')
    expect(errorMessage({ message: 'object message' })).toBe('object message')
  })

  it('serializes plain objects that have no message', () => {
    expect(errorMessage({ code: 42 })).toBe('{"code":42}')
  })

  it('falls back for blank, empty or missing messages', () => {
    expect(errorMessage(new Error('  '), 'fallback')).toBe('fallback')
    expect(errorMessage('   ', 'fallback')).toBe('fallback')
    expect(errorMessage({}, 'fallback')).toBe('fallback')
    expect(errorMessage(null)).toBe('未知错误')
    expect(errorMessage(undefined)).toBe('未知错误')
  })
})
