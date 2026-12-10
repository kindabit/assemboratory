import { quantileToZ } from './createLightShafts'

/**
 * 漂移轨迹的关键帧：把分位点等分成若干段，每一段映射到正态分布里的位置。
 *
 * 光柱沿这条轨迹匀速前进，所有光柱同步前进，任意时刻的位置就服从同一个正态分布。
 * 位置由 `--shaft-center` 和 `--shaft-spread` 决定，所以关键帧本身与分布参数无关。
 */
export function buildFlowKeyframes(steps = 48): string {
  const stops = Array.from({ length: steps + 1 }, (_, index) => {
    return `${((index / steps) * 100).toFixed(2)}%{transform:translateX(calc(var(--shaft-center) + var(--shaft-spread) * ${quantileToZ(index / steps).toFixed(4)}))}`
  })
  return `@keyframes light-shaft-flow{${stops.join('')}}`
}
