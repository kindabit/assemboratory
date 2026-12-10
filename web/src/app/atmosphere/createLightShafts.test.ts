import { describe, expect, it } from 'vitest'
import { createLightShafts, QUANTILE_LIMIT, quantileToZ, type LightShaft } from './createLightShafts'
import { fraction } from './random'

/** 某一时刻的分位点，与 lightShafts.css 的移动方向一致。 */
function quantileAt({ duration, delay, rightward }: LightShaft, time: number): number {
  const progress = fraction((time - delay) / duration)
  return rightward ? progress : 1 - progress
}

/** 某一时刻的位置（占容器宽度的百分比），与 flowKeyframes 的轨迹一致。 */
function position(shaft: LightShaft, time: number): number {
  return 33 + 24 * quantileToZ(quantileAt(shaft, time))
}

/** 某一时刻的亮度（0 ~ 1），与 lightShafts.css 的关键帧一致：出现与消失的淡入淡出，乘以明暗起伏。 */
function brightness({ peak, duration, delay, waveDuration, waveDelay }: LightShaft, time: number): number {
  const progress = fraction((time - delay) / duration)
  const fade = Math.min(1, progress / 0.1, (1 - progress) / 0.1)
  const wave = fraction((time - waveDelay) / waveDuration)
  return fade * (0.3 + 0.7 * peak * Math.sin(Math.PI * wave) ** 2)
}

/** 标准正态分布的累积分布函数，Abramowitz–Stegun 7.1.26 的近似。 */
function normalCdf(value: number): number {
  const x = Math.abs(value) / Math.SQRT2
  const t = 1 / (1 + 0.3275911 * x)
  const erf = 1 - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-x * x)
  return 0.5 * (1 + Math.sign(value) * erf)
}

/** 经验分布与目标分布之间的 Kolmogorov 距离：累积分布函数的最大偏差。 */
function kolmogorovDistance(positions: number[], cdf: (position: number) => number): number {
  const sorted = [...positions].sort((left, right) => left - right)
  return sorted.reduce((worst, position, index) => Math.max(worst, Math.abs(cdf(position) - index / sorted.length), Math.abs(cdf(position) - (index + 1) / sorted.length)), 0)
}

/** 把 [0, 1) 上的点按顺序排好之后，相邻两点之间最大的空档（含首尾相接的那一段）。 */
function largestGap(values: number[]): number {
  const sorted = [...values].sort((left, right) => left - right)
  return sorted.reduce((gap, value, index) => Math.max(gap, index === 0 ? value + 1 - sorted[sorted.length - 1] : value - sorted[index - 1]), 0)
}

describe('createLightShafts', () => {
  it('同一组参数总是生成同一组光柱', () => {
    const options = { count: 6, seed: 7 }
    expect(createLightShafts(options)).toEqual(createLightShafts(options))
    expect(createLightShafts({ ...options, seed: 8 })).not.toEqual(createLightShafts(options))
  })

  it('光柱的参数都在合理范围内，并且朝同一个方向倾斜', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    expect(shafts).toHaveLength(40)
    for (const shaft of shafts) {
      expect(Math.abs(shaft.z)).toBeLessThanOrEqual(QUANTILE_LIMIT)
      expect(shaft.width).toBeGreaterThan(0)
      expect(shaft.angle).toBeLessThan(0)
      expect(shaft.peak).toBeGreaterThan(0)
      expect(shaft.peak).toBeLessThanOrEqual(1)
      expect(shaft.duration).toBeGreaterThan(0)
      expect(shaft.delay).toBeLessThanOrEqual(0)
      expect(shaft.delay).toBeGreaterThanOrEqual(-shaft.duration)
      expect(shaft.waveDuration).toBeGreaterThan(0)
      expect(shaft.waveDelay).toBeLessThanOrEqual(0)
      expect(shaft.waveDelay).toBeGreaterThanOrEqual(-shaft.waveDuration)
    }
  })

  it('相邻的光柱方向相反：一半从左流向右，一半从右流向左', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    expect(shafts.filter((shaft) => shaft.rightward)).toHaveLength(20)
    expect(shafts.filter((shaft) => !shaft.rightward)).toHaveLength(20)
    expect(shafts.every((shaft, index) => index === 0 || shaft.rightward !== shafts[index - 1].rightward)).toBe(true)
  })

  it('任意时刻，每一组光柱的分位点都均匀铺满整个区间', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    for (let time = 0; time < 600; time += 7) {
      for (const rightward of [true, false]) {
        const quantiles = shafts.filter((shaft) => shaft.rightward === rightward).map((shaft) => quantileAt(shaft, time))
        expect(largestGap(quantiles)).toBeLessThan(0.1)
      }
    }
  })

  it('任意时刻的位置都服从同一个正态分布，中心处最密集', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    const cdf = (position: number) => normalCdf((position - 33) / 24)
    let worst = 0
    for (let time = 0; time < 600; time += 1) {
      const positions = shafts.map((shaft) => position(shaft, time))
      worst = Math.max(worst, kolmogorovDistance(positions, cdf))
      // 中心两侧各 6% 的范围内，光柱比两侧各 24% 之外更多。
      const near = positions.filter((x) => Math.abs(x - 33) < 6).length
      expect(near).toBeGreaterThan(positions.filter((x) => x > 69).length)
      expect(near).toBeGreaterThan(positions.filter((x) => x < -3).length)
    }
    expect(worst).toBeLessThan(0.06)
  })

  it('明暗按光柱当前的位置起伏：同一组里沿流动方向依次推进，像一列波', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    for (const time of [0, 13, 57, 120, 300]) {
      for (const rightward of [true, false]) {
        // 按流动方向的先后排列：向右的一组从左到右，向左的一组从右到左。
        const ordered = shafts
          .filter((shaft) => shaft.rightward === rightward)
          .sort((left, right) => (rightward ? quantileAt(left, time) - quantileAt(right, time) : quantileAt(right, time) - quantileAt(left, time)))
        const phases = ordered.map((shaft) => fraction((time - shaft.waveDelay) / shaft.waveDuration))
        for (let index = 1; index < phases.length; index += 1) {
          const step = fraction(phases[index] - phases[index - 1] + 0.5) - 0.5
          expect(step).toBeLessThan(0)
          expect(step).toBeGreaterThan(-0.5)
        }
      }
    }
  })

  it('光柱连绵不绝：任意时刻，中心附近任何一段都有可见的光柱', () => {
    const shafts = createLightShafts({ count: 40, seed: 3 })
    for (let time = 0; time < 300; time += 1) {
      for (let left = 9; left < 57; left += 12) {
        const lit = shafts.filter((shaft) => position(shaft, time) >= left && position(shaft, time) < left + 12 && brightness(shaft, time) > 0.1)
        expect(lit.length).toBeGreaterThanOrEqual(1)
      }
    }
  })
})
