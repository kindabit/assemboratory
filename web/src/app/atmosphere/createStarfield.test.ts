import { describe, expect, it } from 'vitest'
import { createStarfield } from './createStarfield'

describe('createStarfield', () => {
  it('同一组参数总是生成同一片星空', () => {
    const options = { width: 400, height: 300, count: 24, seed: 7 }
    expect(createStarfield(options)).toEqual(createStarfield(options))
    expect(createStarfield({ ...options, seed: 8 })).not.toEqual(createStarfield(options))
  })

  it('光点都落在画布内，并保持层次分明的尺寸与亮度', () => {
    const stars = createStarfield({ width: 400, height: 300, count: 40, seed: 3 })
    expect(stars).toHaveLength(40)
    for (const star of stars) {
      expect(star.x).toBeGreaterThanOrEqual(0)
      expect(star.x).toBeLessThanOrEqual(400)
      expect(star.y).toBeGreaterThanOrEqual(0)
      expect(star.y).toBeLessThanOrEqual(300)
      expect(star.alpha).toBeGreaterThan(0)
      expect(star.alpha).toBeLessThanOrEqual(1)
      expect([1, 1.5, 2]).toContain(star.size)
    }
    expect(new Set(stars.map((star) => star.size)).size).toBeGreaterThan(1)
  })

  it('只让最亮的几颗呼吸，并错开它们的节奏', () => {
    const stars = createStarfield({ width: 400, height: 300, count: 40, seed: 3, twinkles: 5 })
    const twinkling = stars.filter((star) => star.twinkle)
    expect(twinkling).toHaveLength(5)
    const brightest = [...stars].sort((left, right) => right.size * right.alpha - left.size * left.alpha).slice(0, 5)
    const positions = (list: typeof stars) => list.map((star) => `${star.x},${star.y}`).sort()
    expect(positions(twinkling)).toEqual(positions(brightest))
    expect(new Set(twinkling.map((star) => star.delay)).size).toBeGreaterThan(1)
  })
})
