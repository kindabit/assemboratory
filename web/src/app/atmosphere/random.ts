/** 小而快的确定性伪随机数发生器。 */
export function mulberry32(seed: number): () => number {
  let state = seed >>> 0
  return () => {
    state = (state + 0x6d2b79f5) >>> 0
    let value = state
    value = Math.imul(value ^ (value >>> 15), value | 1)
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61)
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296
  }
}

/** 每次调用都返回一个全新的 32 位种子。 */
export function randomSeed(): number {
  return Math.floor(Math.random() * 0x100000000)
}

/** 保留一位小数，不把浮点误差带进样式。 */
export function round(value: number): number {
  return Math.round(value * 10) / 10
}

/** 取小数部分，结果始终在 [0, 1)。 */
export function fraction(value: number): number {
  return value - Math.floor(value)
}

/** 秦九韶算法求多项式的值；系数按高次到低次排列。 */
function polynomial(coefficients: number[], x: number): number {
  return coefficients.reduce((value, coefficient) => value * x + coefficient, 0)
}

// Acklam 的有理逼近：中间区域用一组系数，两侧尾部用另一组；系数都按高次到低次排列。
const MIDDLE = [-39.69683028665376, 220.9460984245205, -275.9285104469687, 138.357751867269, -30.66479806614716, 2.506628277459239]
const MIDDLE_DENOMINATOR = [-54.47609879822406, 161.5858368580409, -155.6989798598866, 66.80131188771972, -13.28068155288572, 1]
const TAIL = [-0.007784894002430293, -0.3223964580411365, -2.400758277161838, -2.549732539343734, 4.374664141464968, 2.938163982698783]
const TAIL_DENOMINATOR = [0.007784695709041462, 0.3224671290700398, 2.445134137142996, 3.754408661907416, 1]
const TAIL_PROBABILITY = 0.02425

/**
 * 标准正态分布的分位数函数（逆累积分布函数）：概率 `p` 对应的偏离量。
 *
 * `normalQuantile(0.5)` 是 0，`normalQuantile(0.975)` 约等于 1.96；
 * 相对误差小于 1.2e-9，足够用来按正态分布摆放光柱。
 */
export function normalQuantile(probability: number): number {
  const p = Math.min(Math.max(probability, 1e-12), 1 - 1e-12)
  if (p < TAIL_PROBABILITY) {
    const q = Math.sqrt(-2 * Math.log(p))
    return polynomial(TAIL, q) / polynomial(TAIL_DENOMINATOR, q)
  }
  if (p > 1 - TAIL_PROBABILITY) {
    const q = Math.sqrt(-2 * Math.log(1 - p))
    return -polynomial(TAIL, q) / polynomial(TAIL_DENOMINATOR, q)
  }
  const q = p - 0.5
  const r = q * q
  return (polynomial(MIDDLE, r) * q) / polynomial(MIDDLE_DENOMINATOR, r)
}
