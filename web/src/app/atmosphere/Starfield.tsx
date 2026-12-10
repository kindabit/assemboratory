import { useMemo } from 'react'
import { cn } from '@/lib/utils'
import { createStarfield, type StarfieldOptions } from './createStarfield'
import './starfield.css'

export interface StarfieldProps extends StarfieldOptions {
  className?: string
}

/**
 * 一层静态的星光点阵，只有最亮的几颗会极缓慢地明暗变化。
 *
 * 静态光点用单个元素的 `box-shadow` 一次画完，不会触发重排或重绘；
 * 呼吸只改 `opacity`，由合成器完成。系统开启“减少动态效果”时光点完全静止。
 * 必须放在创建了层叠上下文的容器里（例如 `isolation: isolate`）。
 */
export function Starfield({ width, height, count, seed, twinkles, className }: StarfieldProps) {
  const stars = useMemo(() => createStarfield({ width, height, count, seed, twinkles }), [width, height, count, seed, twinkles])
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
