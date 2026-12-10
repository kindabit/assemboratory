import { describe, expect, it } from 'vitest'
import { fraction, normalQuantile } from './random'

describe('normalQuantile', () => {
  it('与标准正态分布的已知分位数一致', () => {
    expect(normalQuantile(0.5)).toBeCloseTo(0, 9)
    expect(normalQuantile(0.975)).toBeCloseTo(1.959964, 5)
    expect(normalQuantile(0.025)).toBeCloseTo(-1.959964, 5)
    expect(normalQuantile(0.841344746)).toBeCloseTo(1, 5)
    expect(normalQuantile(0.001)).toBeCloseTo(-3.090232, 5)
    expect(normalQuantile(0.999)).toBeCloseTo(3.090232, 5)
  })

  it('关于 0.5 对称，并且在两端趋于无穷而不会出现 NaN', () => {
    for (const probability of [1e-9, 0.01, 0.2, 0.4, 0.6, 0.8, 0.99, 1 - 1e-9]) {
      expect(normalQuantile(probability)).toBeCloseTo(-normalQuantile(1 - probability), 6)
    }
    expect(normalQuantile(0)).toBeLessThan(-6)
    expect(normalQuantile(1)).toBeGreaterThan(6)
  })
})

describe('fraction', () => {
  it('负数也落在 [0, 1) 内', () => {
    expect(fraction(2.25)).toBeCloseTo(0.25, 12)
    expect(fraction(-0.75)).toBeCloseTo(0.25, 12)
    expect(fraction(-3)).toBe(0)
  })
})
