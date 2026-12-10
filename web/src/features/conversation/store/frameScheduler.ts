/** 约 30fps 的基础帧间隔。 */
export const FRAME_INTERVAL_MS = 1000 / 30
/** 一帧内所有 Agent 渲染回调超过该耗时后临时降频。 */
export const SLOW_FRAME_MS = 12
/** 降频上限。 */
export const MAX_FRAME_INTERVAL_MS = 100

export interface FrameDriver {
  requestFrame(callback: (timestamp: number) => void): number
  cancelFrame(handle: number): void
  now(): number
}

function createDefaultDriver(): FrameDriver {
  if (typeof requestAnimationFrame === 'function') {
    return {
      requestFrame: (callback) => requestAnimationFrame(callback),
      cancelFrame: (handle) => cancelAnimationFrame(handle),
      now: () =>
        typeof performance === 'object' &&
        typeof performance.now === 'function'
          ? performance.now()
          : Date.now(),
    }
  }

  // Node/SSR 兜底；测试应注入确定性的 FrameDriver。
  return {
    requestFrame: (callback) =>
      setTimeout(() => callback(Date.now()), 16) as unknown as number,
    cancelFrame: (handle) =>
      clearTimeout(handle as unknown as ReturnType<typeof setTimeout>),
    now: () => Date.now(),
  }
}

/**
 * 根据上一帧所有回调的总耗时调整下一帧间隔。
 *
 * 超过 12ms 时每帧增加 4ms，低于 6ms 时减少 2ms；恢复速度慢于降频，
 * 避免在临界点附近抖动。基础下限始终是 30fps。
 */
export function adjustedFrameInterval(
  current: number,
  elapsed: number,
): number {
  if (elapsed > SLOW_FRAME_MS) {
    return Math.min(current + 4, MAX_FRAME_INTERVAL_MS)
  }
  if (elapsed < 6) {
    return Math.max(current - 2, FRAME_INTERVAL_MS)
  }
  return current
}

/**
 * 所有 Agent 共享的 rAF 调度器。
 *
 * 每个 key 在一个帧内最多执行一次；回调在帧内批量执行，并在执行完后
 * 根据总耗时调整全局帧间隔。调度器不创建 setInterval，没有任务时不会
 * 持续唤醒。
 */
export class FrameScheduler implements FrameDriver {
  private readonly driver: FrameDriver
  private readonly jobs = new Map<string, () => void>()
  private frameHandle: number | null = null
  private lastFlush = -FRAME_INTERVAL_MS
  private intervalMs = FRAME_INTERVAL_MS

  constructor(driver: FrameDriver = createDefaultDriver()) {
    this.driver = driver
  }

  requestFrame(callback: (timestamp: number) => void): number {
    return this.driver.requestFrame(callback)
  }

  cancelFrame(handle: number): void {
    this.driver.cancelFrame(handle)
  }

  now(): number {
    return this.driver.now()
  }

  get frameIntervalMs(): number {
    return this.intervalMs
  }

  get pendingJobCount(): number {
    return this.jobs.size
  }

  /** 注册/替换某个 Agent 的帧回调。 */
  schedule(key: string, callback: () => void): void {
    this.jobs.set(key, callback)
    this.request()
  }

  /** 取消某个 Agent 尚未执行的帧回调。 */
  unschedule(key: string): void {
    this.jobs.delete(key)
  }

  /** 测试/销毁用：取消回调与已排队的帧。 */
  dispose(): void {
    this.jobs.clear()
    if (this.frameHandle !== null) {
      this.driver.cancelFrame(this.frameHandle)
      this.frameHandle = null
    }
  }

  private request(): void {
    if (this.frameHandle !== null) {
      return
    }
    this.frameHandle = this.driver.requestFrame((timestamp) => {
      this.frameHandle = null
      this.onFrame(timestamp)
    })
  }

  private onFrame(timestamp: number): void {
    if (timestamp - this.lastFlush < this.intervalMs) {
      this.request()
      return
    }
    this.lastFlush = timestamp

    const jobs = [...this.jobs.values()]
    this.jobs.clear()
    const startedAt = this.driver.now()
    for (const job of jobs) {
      try {
        job()
      } catch (error) {
        // 单个 Agent 的渲染异常不能阻断其他 Agent。
        console.error('FrameScheduler job failed', error)
      }
    }
    const elapsed = this.driver.now() - startedAt
    this.intervalMs = adjustedFrameInterval(this.intervalMs, elapsed)

    // 回调内可能注册了新任务。
    if (this.jobs.size > 0) {
      this.request()
    }
  }
}

/** 生产环境共享实例。 */
export const sharedFrameScheduler = new FrameScheduler()
