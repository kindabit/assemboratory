/**
 * 星光点阵的纯函数生成器。
 *
 * 用固定种子生成一张“虚拟画布”上的光点：位置互不扎堆，尺寸和亮度有层次，
 * 最亮的几颗会被标记为缓慢呼吸的光点。组件只负责把结果画出来。
 */

export interface Star {
  readonly x: number
  readonly y: number
  /** 直径（px）。 */
  readonly size: number
  /** 不透明度；越大的光点越亮。 */
  readonly alpha: number
  /** 是否作为呼吸的光点单独渲染。 */
  readonly twinkle: boolean
  /** 呼吸周期（秒）。 */
  readonly duration: number
  /** 呼吸的起始偏移（秒）；负数表示从周期中途开始，避免所有光点同步。 */
  readonly delay: number
}

export interface StarfieldOptions {
  /** 虚拟画布的宽高（px）；超出实际容器的光点会被裁掉。 */
  width: number
  height: number
  count: number
  seed: number
  /** 参与呼吸的光点数量，默认 6。 */
  twinkles?: number
}

/** 小而快的确定性伪随机数发生器。 */
function mulberry32(seed: number): () => number {
  let state = seed >>> 0
  return () => {
    state = (state + 0x6d2b79f5) >>> 0
    let value = state
    value = Math.imul(value ^ (value >>> 15), value | 1)
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61)
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296
  }
}

function round(value: number): number {
  return Math.round(value * 10) / 10
}

export function createStarfield({ width, height, count, seed, twinkles = 6 }: StarfieldOptions): Star[] {
  const random = mulberry32(seed)
  const minDistance = Math.sqrt((width * height) / Math.max(count, 1)) * 0.55
  const stars: Star[] = []

  for (let index = 0; index < count; index += 1) {
    let x = random() * width
    let y = random() * height
    for (let attempt = 0; attempt < 24; attempt += 1) {
      const candidateX = random() * width
      const candidateY = random() * height
      const crowded = stars.some((star) => Math.hypot(star.x - candidateX, star.y - candidateY) < minDistance)
      if (!crowded) {
        x = candidateX
        y = candidateY
        break
      }
    }

    const roll = random()
    const size = roll < 0.68 ? 1 : roll < 0.92 ? 1.5 : 2
    const alpha = size === 1 ? 0.24 + random() * 0.26 : size === 1.5 ? 0.4 + random() * 0.25 : 0.6 + random() * 0.25
    stars.push({
      x: round(x),
      y: round(y),
      size,
      alpha: round(alpha),
      twinkle: false,
      duration: round(8 + random() * 6),
      delay: round(-random() * 12),
    })
  }

  const brightest = new Set(
    [...stars]
      .sort((left, right) => right.size * right.alpha - left.size * left.alpha)
      .slice(0, Math.max(0, twinkles)),
  )
  return stars.map((star) => (brightest.has(star) ? { ...star, twinkle: true } : star))
}
