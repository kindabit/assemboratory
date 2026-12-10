import { describe, expect, it } from 'vitest'

import { CACHE_HEARTBEAT_DURATION_ERROR, cacheHeartbeatDeadline, cacheHeartbeatDeadlineForSave, remainingCacheHeartbeatHours } from './cacheHeartbeat'

const MILLISECONDS_PER_HOUR = 60 * 60 * 1_000

describe('cache heartbeat pure functions', () => {
  const now = 1_700_000_000_000

  it('converts hours to an absolute deadline', () => {
    expect(cacheHeartbeatDeadline('', now)).toBeNull()
    expect(cacheHeartbeatDeadline('0', now)).toBeNull()
    expect(cacheHeartbeatDeadline('1', now)).toBe(now + MILLISECONDS_PER_HOUR)
    expect(cacheHeartbeatDeadline('0.5', now)).toBe(now + MILLISECONDS_PER_HOUR / 2)
  })

  it('rejects invalid durations', () => {
    expect(() => cacheHeartbeatDeadline('-1', now)).toThrow(CACHE_HEARTBEAT_DURATION_ERROR)
    expect(() => cacheHeartbeatDeadline('abc', now)).toThrow(CACHE_HEARTBEAT_DURATION_ERROR)
    expect(() => cacheHeartbeatDeadline(String(Number.MAX_SAFE_INTEGER), now)).toThrow(CACHE_HEARTBEAT_DURATION_ERROR)
  })

  it('formats remaining hours without trailing zeros', () => {
    expect(remainingCacheHeartbeatHours(null, now)).toBeNull()
    expect(remainingCacheHeartbeatHours(now + MILLISECONDS_PER_HOUR, now)).toBe('1')
    expect(remainingCacheHeartbeatHours(now + MILLISECONDS_PER_HOUR * 1.5, now)).toBe('1.5')
    expect(remainingCacheHeartbeatHours(now, now)).toBeNull()
    expect(remainingCacheHeartbeatHours(now - 1, now)).toBeNull()
  })

  it('preserves an untouched deadline to avoid extending it', () => {
    const oldDeadline = now + MILLISECONDS_PER_HOUR * 3
    const initial = '3'
    expect(cacheHeartbeatDeadlineForSave(initial, initial, oldDeadline, now)).toBe(oldDeadline)
    expect(cacheHeartbeatDeadlineForSave('4', initial, oldDeadline, now)).toBe(now + MILLISECONDS_PER_HOUR * 4)
  })
})
