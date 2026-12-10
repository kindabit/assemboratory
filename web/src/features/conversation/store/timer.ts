/** 可注入的定时器，便于 Node 测试中避免真实等待。 */
export interface TimerApi {
  setTimeout(callback: () => void, milliseconds: number): number
  clearTimeout(handle: number): void
}

export const defaultTimer: TimerApi = {
  setTimeout: (callback, milliseconds) =>
    setTimeout(callback, milliseconds) as unknown as number,
  clearTimeout: (handle) =>
    clearTimeout(handle as unknown as ReturnType<typeof setTimeout>),
}

export function reconnectDelay(attempt: number): number {
  const exponent = Math.min(Math.max(attempt, 0), 4)
  return Math.min(500 * 2 ** exponent, 5_000)
}
