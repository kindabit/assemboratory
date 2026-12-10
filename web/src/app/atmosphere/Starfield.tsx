import { useMemo, useState } from 'react'
import { cn } from '@/lib/utils'
import { createStarfield, type StarfieldOptions } from './createStarfield'
import { randomSeed } from './random'
import './starfield.css'

export interface StarfieldProps extends Omit<StarfieldOptions, 'seed'> {
  className?: string
}

/**
 * 一层静态的星光点阵，只有最亮的几颗会极缓慢地明暗变化。
 *
 * 每次挂载都换一片星空：种子是随机的，数量在基准值上下浮动四分之一。
 * 静态光点用单个元素的 `box-shadow` 一次画完，不会触发重排或重绘；
 * 呼吸只改 `opacity`，由合成器完成。系统开启“减少动态效果”时光点完全静止。
 * 必须放在创建了层叠上下文的容器里（例如 `isolation: isolate`）。
 */
export function Starfield({ width, height, count, twinkles, className }: StarfieldProps) {
  const [roll] = useState(() => ({ seed: randomSeed(), spread: 0.75 + Math.random() * 0.5 }))
  const stars = useMemo(
    () => createStarfield({ width, height, count: Math.round(count * roll.spread), seed: roll.seed, twinkles }),
    [width, height, count, twinkles, roll],
  )
  const dust = stars.filter((star) => !star.twinkle)
  const twinkling = stars.filter((star) => star.twinkle)

  return (
    <div className={cn('starfield', className)} aria-hidden="true">
      <i
        className="starfield__dust"
        style={{
          boxShadow: dust.map((star) => `${star.x}px ${star.y}px 0 ${(star.size - 1) / 2}px rgba(196, 216, 255, ${star.alpha})`).join(','),
        }}
      />
      {twinkling.map((star) => (
        <i
          key={`${star.x}-${star.y}`}
          className="starfield__twinkle"
          style={{ left: star.x, top: star.y, animationDuration: `${star.duration}s`, animationDelay: `${star.delay}s` }}
        />
      ))}
    </div>
  )
}
