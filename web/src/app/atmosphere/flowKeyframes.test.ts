import { describe, expect, it } from 'vitest'
import { QUANTILE_LIMIT, quantileToZ } from './createLightShafts'
import { buildFlowKeyframes } from './flowKeyframes'

function offsets(keyframes: string): number[] {
  return [...keyframes.matchAll(/var\(--shaft-spread\) \* (-?[\d.]+)\)/g)].map((match) => Number(match[1]))
}

describe('buildFlowKeyframes', () => {
  it('轨迹从最左端单调走到最右端', () => {
    const stops = offsets(buildFlowKeyframes())
    expect(stops).toHaveLength(49)
    expect(stops[0]).toBeCloseTo(-QUANTILE_LIMIT, 3)
    expect(stops[48]).toBeCloseTo(QUANTILE_LIMIT, 3)
    expect(stops.every((z, index) => index === 0 || z > stops[index - 1])).toBe(true)
  })

  it('轨迹贴合正态分布：每一段的中点与分位数函数相差不到 0.05 个标准差', () => {
    const stops = offsets(buildFlowKeyframes())
    for (let index = 0; index < stops.length - 1; index += 1) {
      const midpoint = (stops[index] + stops[index + 1]) / 2
      expect(Math.abs(midpoint - quantileToZ((index + 0.5) / (stops.length - 1)))).toBeLessThan(0.05)
    }
  })
})
