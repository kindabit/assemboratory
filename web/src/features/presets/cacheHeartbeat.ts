/**
 * 缓存保活时长的纯函数工具。
 *
 * 预设/Agent 配置只保存“心跳间隔 + 最小上下文”，
 * 而 Agent 目录里的“保活截止时间”以绝对毫秒时间存储。这里统一处理小时数与
 * 绝对截止时间的换算，方便新的 Agent 配置组件复用。
 */

export const MILLISECONDS_PER_HOUR = 60 * 60 * 1_000
export const I64_UPPER_BOUND_EXCLUSIVE = 9_223_372_036_854_775_808

export const CACHE_HEARTBEAT_DURATION_ERROR =
  '保活时长必须是有限的非负数值，且换算后的截止时间不能超出 i64 范围'

/**
 * 把“从现在起多少小时”换算成绝对截止时间。
 *
 * 空字符串返回 `null`（不启用）；`0` 也返回 `null`，与旧版行为一致。
 */
export function cacheHeartbeatDeadline(
  value: string,
  nowMs: number,
): number | null {
  const trimmed = value.trim()
  if (trimmed === '') {
    return null
  }
  const hours = Number(trimmed)
  if (!Number.isFinite(hours) || hours < 0) {
    throw new Error(CACHE_HEARTBEAT_DURATION_ERROR)
  }
  if (hours === 0) {
    return null
  }
  const deadline = Math.round(nowMs + hours * MILLISECONDS_PER_HOUR)
  if (
    !Number.isFinite(deadline) ||
    deadline < Number.MIN_SAFE_INTEGER ||
    deadline >= Number.MAX_SAFE_INTEGER
  ) {
    throw new Error(CACHE_HEARTBEAT_DURATION_ERROR)
  }
  return deadline
}

/**
 * 把绝对截止时间格式化成剩余小时数；已过期返回 `null`。
 * 保留最多 9 位小数并去掉尾随 0，便于生成稳定的输入框初值。
 */
export function remainingCacheHeartbeatHours(
  deadline: number | null,
  nowMs: number,
): string | null {
  if (deadline === null) {
    return null
  }
  const remainingMs = deadline - nowMs
  if (!Number.isFinite(remainingMs) || remainingMs <= 0) {
    return null
  }
  const hours = remainingMs / MILLISECONDS_PER_HOUR
  const formatted = hours.toFixed(9)
  return formatted.replace(/0+$/, '').replace(/\.$/, '')
}

/**
 * 保存时决定是否改写截止时间：
 * 用户没有修改输入框时保留原绝对时间，避免一次普通编辑意外延长保活。
 */
export function cacheHeartbeatDeadlineForSave(
  value: string,
  initialValue: string,
  initialDeadline: number | null,
  nowMs: number,
): number | null {
  if (value === initialValue) {
    return initialDeadline
  }
  return cacheHeartbeatDeadline(value, nowMs)
}

export function cacheHeartbeatValidationError(
  interval: number,
  minimalContext: number,
): string | null {
  if (interval < 0) {
    return '心跳间隔不能为负数'
  }
  if (minimalContext < 0) {
    return '最小上下文不能为负数'
  }
  return null
}
