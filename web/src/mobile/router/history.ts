/**
 * 移动端使用的极简 History 路由。
 *
 * 只负责三件事：监听地址变化、对外发布不可变快照、在跳转前询问守卫。
 * 守卫用于“有未保存修改”时拦截返回或跳转；它可以是异步的，期间界面保持不动。
 */

export interface RouteLocation {
  readonly pathname: string
  readonly search: string
}

/** 返回 false 或以 false 结束的 Promise 表示阻止这次跳转。 */
export type NavigationGuard = (next: RouteLocation) => boolean | Promise<boolean>

export interface HistoryTarget {
  readonly location: { pathname: string; search: string }
  readonly history: {
    pushState(data: unknown, unused: string, url?: string | null): void
    replaceState(data: unknown, unused: string, url?: string | null): void
    back(): void
  }
  addEventListener(type: 'popstate', listener: () => void): void
  removeEventListener(type: 'popstate', listener: () => void): void
}

function readLocation(target: HistoryTarget): RouteLocation {
  return { pathname: target.location.pathname, search: target.location.search }
}

function sameLocation(left: RouteLocation, right: RouteLocation): boolean {
  return left.pathname === right.pathname && left.search === right.search
}

function readHref(href: string): RouteLocation {
  const url = new URL(href, 'http://localhost')
  return { pathname: url.pathname, search: url.search }
}

export class MobileHistory {
  private readonly target: HistoryTarget
  private snapshot: RouteLocation
  private readonly listeners = new Set<() => void>()
  private guard: NavigationGuard | null = null
  /** 守卫等待用户决定时为 true；此时新的跳转一律忽略。 */
  private deciding = false
  /** 本次会话内通过 `navigate` 压入的记录数，用来判断返回时是否有站内历史。 */
  private depth = 0

  constructor(target: HistoryTarget) {
    this.target = target
    this.snapshot = readLocation(target)
    target.addEventListener('popstate', this.handlePopState)
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  readonly getSnapshot = (): RouteLocation => this.snapshot

  /** 当前地址；跳转被守卫拦下时它与地址栏保持一致。 */
  get href(): string {
    return `${this.snapshot.pathname}${this.snapshot.search}`
  }

  /** 同一时间只有一个守卫；传 `null` 取消。 */
  setGuard(guard: NavigationGuard | null): void {
    this.guard = guard
  }

  /** 停止监听地址变化；之后不应再使用这个实例。 */
  dispose(): void {
    this.target.removeEventListener('popstate', this.handlePopState)
    this.listeners.clear()
    this.guard = null
  }

  /** 跳转到站内地址（以 `/m` 开头）。返回是否真的跳转。 */
  async navigate(href: string, options: { replace?: boolean } = {}): Promise<boolean> {
    if (this.deciding) {
      return false
    }
    const next = readHref(href)
    if (sameLocation(next, this.snapshot)) {
      return true
    }
    this.deciding = true
    try {
      if (!(await this.allow(next))) {
        return false
      }
      if (options.replace === true) {
        this.target.history.replaceState(null, '', href)
      } else {
        this.target.history.pushState(null, '', href)
        this.depth += 1
      }
      this.commit(readLocation(this.target))
      return true
    } finally {
      this.deciding = false
    }
  }

  /**
   * 返回上一个页面。浏览器里没有本次会话压入的站内记录时（例如直接打开深链接），
   * 改为跳到 `fallbackHref` 并替换当前记录。
   */
  back(fallbackHref: string): void {
    if (this.depth > 0) {
      this.target.history.back()
      return
    }
    void this.navigate(fallbackHref, { replace: true })
  }

  private async allow(next: RouteLocation): Promise<boolean> {
    if (this.guard === null) {
      return true
    }
    try {
      return (await this.guard(next)) === true
    } catch {
      // 守卫自身出错时保守处理：不跳转。
      return false
    }
  }

  private readonly handlePopState = (): void => {
    const next = readLocation(this.target)
    if (this.deciding) {
      // 另一个跳转还在等待用户决定：把地址恢复成当前页面。
      this.target.history.pushState(null, '', this.href)
      return
    }
    if (sameLocation(next, this.snapshot)) {
      return
    }
    this.deciding = true
    void this.allow(next).then(
      (allowed) => {
        if (allowed) {
          this.depth = Math.max(0, this.depth - 1)
          this.commit(next)
        } else {
          // 地址栏已经后退，但页面不该离开：补一条当前地址把记录接回来。
          this.target.history.pushState(null, '', this.href)
        }
        this.deciding = false
      },
      () => {
        this.deciding = false
      },
    )
  }

  private commit(next: RouteLocation): void {
    if (sameLocation(next, this.snapshot)) {
      return
    }
    this.snapshot = next
    for (const listener of this.listeners) {
      listener()
    }
  }
}
