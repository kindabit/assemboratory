import type {
  UsageStatisticsQuery,
  UsageStatisticsRecord,
  UsageStatisticsSummary,
} from '@/types/contract'

export const USAGE_PAGE_SIZE = 50
export const DAY_MILLISECONDS = 24 * 60 * 60 * 1_000

export type UsageRange = '7d' | '30d' | 'all'

export const USAGE_RANGE_OPTIONS: ReadonlyArray<{
  value: UsageRange
  label: string
  description: string
}> = [
  { value: '7d', label: '近 7 天', description: '最近七天' },
  { value: '30d', label: '近 30 天', description: '最近三十天' },
  { value: 'all', label: '全部', description: '全部历史记录' },
]

export function usageRangeLabel(range: UsageRange): string {
  return (
    USAGE_RANGE_OPTIONS.find((option) => option.value === range)?.label ?? '全部'
  )
}

/** 返回包含起始时间的下界；`all` 不限制起始时间。 */
export function usageRangeStart(
  range: UsageRange,
  now: number,
): number | null {
  switch (range) {
    case '7d':
      return now - 7 * DAY_MILLISECONDS
    case '30d':
      return now - 30 * DAY_MILLISECONDS
    case 'all':
      return null
  }
}

export interface UsageFilters {
  range: UsageRange
  providerId: string
  modelId: string
}

export const DEFAULT_USAGE_FILTERS: Readonly<UsageFilters> = Object.freeze({
  range: '30d',
  providerId: '',
  modelId: '',
})

/**
 * 组装后端查询参数。空字符串代表“全部”，转换成 `null`；
 * 结束时间始终为 `now`，避免把未来时间戳的记录算进汇总。
 */
export function buildUsageQuery(
  filters: UsageFilters,
  page: number,
  now: number,
): UsageStatisticsQuery {
  return {
    startTime: usageRangeStart(filters.range, now),
    endTime: now,
    providerId: filters.providerId === '' ? null : filters.providerId,
    modelId: filters.modelId === '' ? null : filters.modelId,
    page: Math.max(1, Math.trunc(page)),
    pageSize: USAGE_PAGE_SIZE,
  }
}

/** 至少返回 1 页，保证“第 1 / 1 页”在空结果时也成立。 */
export function pageCount(total: number, pageSize: number = USAGE_PAGE_SIZE): number {
  if (!Number.isFinite(total) || total <= 0 || pageSize <= 0) {
    return 1
  }
  return Math.max(1, Math.ceil(total / pageSize))
}

/** 将页码限制在 `[1, pageCount]` 内。 */
export function clampPage(
  page: number,
  total: number,
  pageSize: number = USAGE_PAGE_SIZE,
): number {
  const maxPage = pageCount(total, pageSize)
  if (!Number.isFinite(page)) {
    return 1
  }
  return Math.min(maxPage, Math.max(1, Math.trunc(page)))
}

export function formatOptionalTokens(value: number | null): string {
  return value === null ? '—' : value.toLocaleString('zh-CN')
}

export function formatUsageTimestamp(timestamp: number): string {
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) {
    return '—'
  }
  return new Intl.DateTimeFormat('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  }).format(date)
}

export const EMPTY_USAGE_SUMMARY: Readonly<UsageStatisticsSummary> =
  Object.freeze({
    requestCount: 0,
    promptTokens: 0,
    cacheHitTokens: 0,
    cacheMissTokens: 0,
    completionTokens: 0,
    reasoningTokens: 0,
    outputTokens: 0,
  })

/** 汇总卡片使用的展示顺序；缓存命中率是派生值，不单独请求。 */
export function usageSummaryCards(
  summary: Readonly<UsageStatisticsSummary>,
): ReadonlyArray<{ label: string; value: string }> {
  const cacheTotal = summary.cacheHitTokens + summary.cacheMissTokens
  const hitRate =
    cacheTotal > 0
      ? `${((summary.cacheHitTokens / cacheTotal) * 100).toFixed(1)}%`
      : '—'
  return [
    { label: '请求数', value: summary.requestCount.toLocaleString('zh-CN') },
    {
      label: 'Prompt tokens',
      value: summary.promptTokens.toLocaleString('zh-CN'),
    },
    {
      label: '缓存命中',
      value: summary.cacheHitTokens.toLocaleString('zh-CN'),
    },
    {
      label: '缓存未命中',
      value: summary.cacheMissTokens.toLocaleString('zh-CN'),
    },
    { label: '缓存命中率', value: hitRate },
    {
      label: 'Completion tokens',
      value: summary.completionTokens.toLocaleString('zh-CN'),
    },
    {
      label: '思维链 tokens',
      value: summary.reasoningTokens.toLocaleString('zh-CN'),
    },
    {
      label: '输出 tokens',
      value: summary.outputTokens.toLocaleString('zh-CN'),
    },
  ]
}

export function isUsageEmpty(rows: readonly UsageStatisticsRecord[]): boolean {
  return rows.length === 0
}
