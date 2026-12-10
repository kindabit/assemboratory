/**
 * 欢迎页顶部光柱的纯函数生成器。
 *
 * 给定种子时结果完全确定。每根光柱在分布里占一个分位点（0 在最左端，1 在最右端），
 * 并匀速走完整个分布：偶数位置的光柱从左走到右，奇数位置的光柱从右走到左。
 * 所有光柱同步前进，所以任意时刻它们的分位点仍然均匀铺满 [0, 1]，位置也就始终服从同一个预设分布。
 * 明暗和长短按光柱当前的分位点像波一样起伏：两组波的波峰数和周期不同，方向相反，
 * 叠加后是一片连绵起伏的光。组件只负责把它们画出来。
 */

import { fraction, mulberry32, normalQuantile, round } from './random'

export interface LightShaft {
  /** 起始位置偏离中心的倍数（标准差）；动画没有运行时停在这里。 */
  readonly z: number
  /** 宽度（占容器宽度的百分比）。 */
  readonly width: number
  /** 倾角（度）；负值表示光柱从左上向右下倾斜。 */
  readonly angle: number
  /** 明暗波峰时的不透明度。 */
  readonly peak: number
  /** 走完整个分布的周期（秒）。 */
  readonly duration: number
  /** 周期内的起始偏移（秒）；负数表示从周期中途开始。 */
  readonly delay: number
  /** 明暗起伏的周期（秒）。 */
  readonly waveDuration: number
  /** 明暗起伏的起始偏移（秒）；负数表示从周期中途开始。 */
  readonly waveDelay: number
  /** 是否从左向右移动。 */
  readonly rightward: boolean
}

export interface LightShaftsOptions {
  count: number
  seed: number
}

/** 分位点两端的截断位置（标准差）：光柱不会走到离中心更远的地方。 */
export const QUANTILE_LIMIT = 2.6

/** 分位点对应的标准差倍数，截断在 ±QUANTILE_LIMIT 之内。 */
export function quantileToZ(probability: number): number {
  return Math.min(Math.max(normalQuantile(probability), -QUANTILE_LIMIT), QUANTILE_LIMIT)
}

/** 两组光柱各自的波峰数（整个分布里的明暗波峰个数）、明暗起伏的周期（秒）与走完分布的周期（秒）。 */
const RIGHTWARD = { crests: 2, period: 60, travel: 240 }
const LEFTWARD = { crests: 3, period: 72, travel: 300 }

export function createLightShafts({ count, seed }: LightShaftsOptions): LightShaft[] {
  const random = mulberry32(seed)
  const shafts: LightShaft[] = []

  for (let index = 0; index < count; index += 1) {
    const rightward = index % 2 === 0
    const { crests, period, travel } = rightward ? RIGHTWARD : LEFTWARD
    // 分层抽样：把分位区间等分成 count 段，每段取一个点；光柱既不会扎堆，也不会留下空档。
    const quantile = (index + 0.25 + random() * 0.5) / count
    const width = round(4 + random() * 6)
    // 明暗按光柱当前的分位点计算相位。光柱顺着波前进，所以波经过它的周期比 period 长。
    const waveDuration = round(1 / Math.max(1 / period - crests / travel, 0.2 / period))
    const wavePhase = fraction((rightward ? -crests : crests) * quantile)
    shafts.push({
      z: round(quantileToZ(quantile)),
      width,
      angle: round(-(14 + random() * 8)),
      peak: round(0.45 + random() * 0.55),
      duration: travel,
      // 从右向左的一组反向播放，分位点从 1 往回走，所以起点是 1 - quantile。
      delay: round(-(rightward ? quantile : 1 - quantile) * travel),
      waveDuration,
      waveDelay: round(-wavePhase * waveDuration),
      rightward,
    })
  }

  return shafts
}
