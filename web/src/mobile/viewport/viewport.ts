/**
 * 可见视口跟踪。
 *
 * 输入法弹出时，`window.innerHeight`（布局视口）通常不变，而 `visualViewport.height`
 * 会急剧变小，iOS 上还会伴随 `offsetTop` 偏移。这里把可见区域写进 CSS 变量，
 * 移动端根容器据此定位和定高，页面就始终贴着输入法上沿，不会被键盘遮住。
 */

export interface ViewportMetrics {
  /** 可见视口高度（px）。 */
  readonly height: number
  /** 可见视口顶部相对布局视口的偏移（px）。 */
  readonly offsetTop: number
  /** 输入法占用的高度（px）；没有输入法时为 0。 */
  readonly keyboardInset: number
  readonly keyboardOpen: boolean
}

export interface ViewportTarget {
  readonly innerHeight: number
  readonly visualViewport:
    | {
        readonly height: number
        readonly offsetTop: number
        addEventListener(type: 'resize' | 'scroll', listener: () => void): void
        removeEventListener(type: 'resize' | 'scroll', listener: () => void): void
      }
    | null
    | undefined
  readonly documentElement: { readonly style: { setProperty(property: string, value: string): void } }
}

/** 高度差超过这个值才认为是输入法；地址栏、工具栏的变化远小于它。 */
export const KEYBOARD_THRESHOLD = 96

export const VIEWPORT_HEIGHT_VARIABLE = '--m-vh'
export const VIEWPORT_TOP_VARIABLE = '--m-v-top'

export function readViewportMetrics(target: ViewportTarget): ViewportMetrics {
  const viewport = target.visualViewport
  const height = viewport ? viewport.height : target.innerHeight
  const offsetTop = viewport ? viewport.offsetTop : 0
  const keyboardInset = Math.max(0, Math.round(target.innerHeight - height - offsetTop))
  return { height, offsetTop, keyboardInset, keyboardOpen: keyboardInset >= KEYBOARD_THRESHOLD }
}

export interface ViewportSnapshot {
  readonly keyboardOpen: boolean
}

/**
 * 视口状态的外部 store。
 *
 * 高度和偏移只写 CSS 变量，不触发 React 更新；只有“输入法是否弹出”翻转时
 * 才发布新快照，避免键盘动画期间反复重渲染。
 */
export class ViewportStore {
  private readonly target: ViewportTarget
  private snapshot: ViewportSnapshot
  private readonly listeners = new Set<() => void>()
  private tracking = 0

  constructor(target: ViewportTarget) {
    this.target = target
    const metrics = readViewportMetrics(target)
    this.snapshot = { keyboardOpen: metrics.keyboardOpen }
    this.apply(metrics)
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  readonly getSnapshot = (): ViewportSnapshot => this.snapshot

  /** 开始跟踪；返回停止函数。多次调用按引用计数。 */
  start(): () => void {
    this.tracking += 1
    if (this.tracking === 1) {
      const viewport = this.target.visualViewport
      viewport?.addEventListener('resize', this.update)
      viewport?.addEventListener('scroll', this.update)
      this.update()
    }
    let stopped = false
    return () => {
      if (stopped) {
        return
      }
      stopped = true
      this.tracking -= 1
      if (this.tracking === 0) {
        const viewport = this.target.visualViewport
        viewport?.removeEventListener('resize', this.update)
        viewport?.removeEventListener('scroll', this.update)
      }
    }
  }

  private readonly update = (): void => {
    const metrics = readViewportMetrics(this.target)
    this.apply(metrics)
    if (metrics.keyboardOpen === this.snapshot.keyboardOpen) {
      return
    }
    this.snapshot = { keyboardOpen: metrics.keyboardOpen }
    for (const listener of this.listeners) {
      listener()
    }
  }

  private apply(metrics: ViewportMetrics): void {
    const style = this.target.documentElement.style
    style.setProperty(VIEWPORT_HEIGHT_VARIABLE, `${Math.round(metrics.height)}px`)
    style.setProperty(VIEWPORT_TOP_VARIABLE, `${Math.round(metrics.offsetTop)}px`)
  }
}

/** 浏览器环境的全局实例。 */
export const viewport = new ViewportStore({
  innerHeight: window.innerHeight,
  visualViewport: window.visualViewport,
  documentElement: document.documentElement,
})
