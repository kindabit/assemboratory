import { createStarfield } from '@/app/atmosphere/createStarfield'
import './MobileAtmosphere.css'

const FIELD_WIDTH = 390
const FIELD_HEIGHT = 844

/** 固定的种子：每次打开都是同一片星空，不随挂载重新生成。 */
const STARS = createStarfield({ width: FIELD_WIDTH, height: FIELD_HEIGHT, count: 64, seed: 20241211, twinkles: 0 })

/**
 * 深海星光的静态背景：海面微光、海床渐变与一层不会动的星点。
 *
 * 没有光柱，也没有明暗变化：整层只绘制一次，滚动和输入法弹出时都不会重绘，
 * 换取更低的发热与耗电。星点位置复用桌面端的纯函数生成器，观感与桌面端一致。
 */
export function MobileAtmosphere() {
  return (
    <div className="m-atmosphere" aria-hidden="true">
      <svg className="m-atmosphere__stars" viewBox={`0 0 ${FIELD_WIDTH} ${FIELD_HEIGHT}`} preserveAspectRatio="xMidYMid slice">
        {STARS.map((star) => (
          <g key={`${star.x}-${star.y}`}>
            {star.size >= 2 ? <circle className="m-atmosphere__halo" cx={star.x} cy={star.y} r={5} opacity={star.alpha * 0.22} /> : null}
            <circle className="m-atmosphere__star" cx={star.x} cy={star.y} r={star.size / 2} opacity={star.alpha} />
          </g>
        ))}
      </svg>
    </div>
  )
}
