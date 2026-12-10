import { describe, expect, it } from 'vitest'
import { INITIAL_PREVIEW_QUALITY, MAX_PREVIEW_BYTES, MAX_PREVIEW_EDGE, planPreviewAttempts, PREVIEW_MAX_ATTEMPTS } from './preview'

describe('WebP preview plan', () => {
  it('uses the documented limits', () => {
    expect(MAX_PREVIEW_EDGE).toBe(640)
    expect(MAX_PREVIEW_BYTES).toBe(512 * 1024)
    expect(INITIAL_PREVIEW_QUALITY).toBe(0.82)
    expect(PREVIEW_MAX_ATTEMPTS).toBe(5)
  })

  it('starts at 640px longest edge and degrades quality at most five times', () => {
    const attempts = planPreviewAttempts(1280, 720)
    expect(attempts).toHaveLength(5)
    expect(attempts[0]).toEqual({
      width: 640,
      height: 360,
      maxEdge: 640,
      quality: 0.82,
    })
    expect(attempts.map((attempt) => attempt.quality)).toEqual([0.82, 0.7, 0.58, 0.5, 0.5])
    for (const attempt of attempts) {
      expect(Math.max(attempt.width, attempt.height)).toBeLessThanOrEqual(640)
      expect(attempt.width).toBeGreaterThan(0)
      expect(attempt.height).toBeGreaterThan(0)
    }
  })

  it('never upscales small images', () => {
    const attempts = planPreviewAttempts(100, 50)
    expect(attempts[0]).toMatchObject({ width: 100, height: 50, maxEdge: 640 })
    expect(attempts.every((attempt) => attempt.width <= 100)).toBe(true)
  })

  it('returns no attempt for invalid dimensions', () => {
    expect(planPreviewAttempts(0, 100)).toEqual([])
    expect(planPreviewAttempts(100, -1)).toEqual([])
  })
})
