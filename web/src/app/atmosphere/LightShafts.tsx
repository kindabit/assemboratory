import { useMemo, useState, type CSSProperties } from 'react'
import { cn } from '@/lib/utils'
import { createLightShafts } from './createLightShafts'
import { buildFlowKeyframes } from './flowKeyframes'
import { randomSeed } from './random'
import './lightShafts.css'

const FLOW_KEYFRAMES = buildFlowKeyframes()

export interface LightShaftsProps {
  /** 光柱数量。 */
  count: number
  /** 分布的中心：光柱最密集的位置（占容器宽度的百分比），默认 33。 */
  center?: number
  /** 分布的标准差：越小越集中在中心（占容器宽度的百分比），默认 24。 */
  spread?: number
  className?: string
}

/**
 * 欢迎页顶部的动态光柱：许多细光柱分成两组，一组从左流向右，一组从右流向左。
 *
 * 所有光柱在分布里同步前进，所以任意时刻的位置都服从同一个正态分布：
 * `center` 是最密集的位置，`spread` 越小越集中。越靠近中心流得越慢，越靠近两端流得越快。
 * 明暗和长短按光柱当前的位置像波一样起伏，两组波方向相反，叠加成一片连绵起伏的光。
 * 每次挂载都换一组光柱；每根光柱只动画 `opacity` 与 `transform`，由合成器完成。
 * 系统开启“减少动态效果”时光柱静止在各自的起点。
 * 必须放在创建了层叠上下文的容器里（例如 `isolation: isolate`）。
 */
export function LightShafts({ count, center = 33, spread = 24, className }: LightShaftsProps) {
  const [seed] = useState(randomSeed)
  const shafts = useMemo(() => createLightShafts({ count, seed }), [count, seed])

  return (
    <div
      className={cn('light-shafts', className)}
      style={{ '--shaft-center': `${center}%`, '--shaft-spread': `${spread}%` } as CSSProperties}
      aria-hidden="true"
    >
      <style>{FLOW_KEYFRAMES}</style>
      {shafts.map((shaft, index) => (
        <i
          key={index}
          className={cn('light-shaft', !shaft.rightward && 'light-shaft--leftward')}
          style={
            {
              '--shaft-z': shaft.z,
              '--shaft-duration': `${shaft.duration}s`,
              '--shaft-delay': `${shaft.delay}s`,
            } as CSSProperties
          }
        >
          <i
            className="light-shaft__beam"
            style={
              {
                '--shaft-width': `${shaft.width}%`,
                '--shaft-angle': `${shaft.angle}deg`,
                '--shaft-peak': shaft.peak,
                '--shaft-wave-duration': `${shaft.waveDuration}s`,
                '--shaft-wave-delay': `${shaft.waveDelay}s`,
              } as CSSProperties
            }
          />
        </i>
      ))}
    </div>
  )
}
